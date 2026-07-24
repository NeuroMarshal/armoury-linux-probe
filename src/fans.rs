use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use crate::Result;
use crate::output::{item, row, section};
use crate::sysfs::{read_i64, read_trim, sorted_dirs, write_value, write_value_checked};

const POINTS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fan {
    Cpu,
    Gpu,
    Mid,
}

impl Fan {
    fn channel(self) -> usize {
        match self {
            Self::Cpu => 1,
            Self::Gpu => 2,
            Self::Mid => 3,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Gpu => "gpu",
            Self::Mid => "mid",
        }
    }

    fn parse(value: &str) -> Result<Self> {
        match value.to_ascii_lowercase().as_str() {
            "cpu" | "1" => Ok(Self::Cpu),
            "gpu" | "2" => Ok(Self::Gpu),
            "mid" | "middle" | "3" => Ok(Self::Mid),
            _ => Err(format!("unknown fan {value:?}; expected cpu, gpu, or mid").into()),
        }
    }
}

const FANS: [Fan; 3] = [Fan::Cpu, Fan::Gpu, Fan::Mid];

#[derive(Clone, Debug, PartialEq, Eq)]
struct Curve {
    fan: Fan,
    pwm: [u8; POINTS],
    temp: [u8; POINTS],
    mode: u8,
}

impl Curve {
    fn read(root: &Path, fan: Fan) -> Result<Self> {
        let channel = fan.channel();
        let mut pwm = [0; POINTS];
        let mut temp = [0; POINTS];
        for index in 1..=POINTS {
            pwm[index - 1] = read_u8(root.join(format!("pwm{channel}_auto_point{index}_pwm")))?;
            temp[index - 1] = read_u8(root.join(format!("pwm{channel}_auto_point{index}_temp")))?;
        }
        let mode = read_u8(root.join(format!("pwm{channel}_enable")))?;
        Ok(Self {
            fan,
            pwm,
            temp,
            mode,
        })
    }

    fn human(&self) -> String {
        let points = self
            .temp
            .iter()
            .zip(self.pwm)
            .map(|(temp, pwm)| format!("{temp}C:{}%({pwm})", pwm_to_percent(pwm)))
            .collect::<Vec<_>>()
            .join(" ");
        format!("mode={} ({}) {points}", self.mode, mode_name(self.mode))
    }
}

pub fn run(args: &[String]) -> Result<()> {
    match args.first().map(String::as_str) {
        None | Some("show") => show(args.get(1).map(String::as_str)),
        Some("set") => set(args),
        Some("automatic") | Some("auto") => set_mode(args, 2),
        Some("defaults") | Some("reset") => set_mode(args, 3),
        Some(other) => Err(format!(
            "unknown fan command {other:?}; use show, set, automatic, or defaults"
        )
        .into()),
    }
}

fn show(selected: Option<&str>) -> Result<()> {
    section("Fan curves");
    let root = find_root()?;
    row("Provider", root.display());
    let wanted = selected.map(Fan::parse).transpose()?;
    let mut found = false;
    for fan in supported_fans(&root) {
        if wanted.is_some_and(|wanted| wanted != fan) {
            continue;
        }
        found = true;
        row(fan.name(), Curve::read(&root, fan)?.human());
    }
    if !found {
        item("requested fan channel is not exported by this machine");
    }
    Ok(())
}

fn set(args: &[String]) -> Result<()> {
    if args.len() < 3 {
        return Err(
            "usage: fan set FAN T1:P1%,...,T8:P8% [--apply]; exactly eight points required".into(),
        );
    }
    let fan = Fan::parse(&args[1])?;
    let apply = args.iter().any(|arg| arg == "--apply");
    let keep_mode = args.iter().any(|arg| arg == "--keep-mode");
    let raw_snapshot = args.iter().any(|arg| arg == "--raw-snapshot");
    if raw_snapshot && !keep_mode {
        return Err("--raw-snapshot is only valid together with --keep-mode".into());
    }
    let mut requested = parse_curve(fan, &args[2], !raw_snapshot)?;
    section("Fan curve transaction");
    row("Fan", fan.name());
    row("Requested", requested.human());
    row("Mode", if apply { "APPLY" } else { "DRY RUN" });
    if !apply {
        row(
            "Apply with",
            "append --apply; root permission is normally required",
        );
        return Ok(());
    }

    let root = find_root()?;
    require_supported(&root, fan)?;
    let snapshots = snapshot_all(&root)?;
    if keep_mode {
        requested.mode = Curve::read(&root, fan)?.mode;
        row("Enable state", format!("preserved at {}", requested.mode));
    }
    let result = write_curve_inner(&root, &requested, !keep_mode).and_then(|()| {
        let actual = Curve::read(&root, fan)?;
        if actual == requested {
            Ok(())
        } else {
            Err(format!(
                "fan readback mismatch: requested {}, got {}",
                requested.human(),
                actual.human()
            )
            .into())
        }
    });

    if let Err(error) = result {
        let rollback = restore_all(&root, &snapshots);
        return match rollback {
            Ok(()) => {
                Err(format!("fan write failed and original curves were restored: {error}").into())
            }
            Err(rollback_error) => Err(format!(
                "fan write failed: {error}; rollback also failed: {rollback_error}"
            )
            .into()),
        };
    }
    row("Readback", Curve::read(&root, fan)?.human());
    Ok(())
}

fn set_mode(args: &[String], mode: u8) -> Result<()> {
    if args.len() < 2 {
        return Err(
            "usage: fan automatic FAN|all [--apply], or fan defaults FAN|all [--apply]".into(),
        );
    }
    let apply = args.iter().any(|arg| arg == "--apply");
    let root = find_root()?;
    let targets = if args[1] == "all" {
        supported_fans(&root)
    } else {
        vec![Fan::parse(&args[1])?]
    };
    if targets.is_empty() {
        return Err("no fan-curve channels are exported".into());
    }

    section("Fan control mode");
    row(
        "Requested",
        format!(
            "{} -> {}",
            targets
                .iter()
                .map(|fan| fan.name())
                .collect::<Vec<_>>()
                .join(","),
            mode_name(mode)
        ),
    );
    row("Mode", if apply { "APPLY" } else { "DRY RUN" });
    if !apply {
        return Ok(());
    }

    let snapshots = snapshot_all(&root)?;
    for target in &targets {
        require_supported(&root, *target)?;
        let path = root.join(format!("pwm{}_enable", target.channel()));
        if let Err(error) = write_mode(&path, mode) {
            let rollback = restore_all(&root, &snapshots);
            return match rollback {
                Ok(()) => Err(format!(
                    "mode write failed and original curves were restored: {error}"
                )
                .into()),
                Err(rollback_error) => Err(format!(
                    "mode write failed: {error}; rollback also failed: {rollback_error}"
                )
                .into()),
            };
        }
    }
    for target in targets {
        row(target.name(), Curve::read(&root, target)?.human());
    }
    Ok(())
}

fn write_mode(path: &Path, mode: u8) -> Result<()> {
    if mode != 3 {
        write_value_checked(path, &mode.to_string(), Duration::from_secs(2))?;
        return Ok(());
    }

    // pwmN_enable=3 is a reset action, not a persistent state. The driver may
    // expose 2 (automatic) immediately after accepting it, so requiring an
    // exact readback of 3 would incorrectly report failure after a real reset.
    write_value(path, "3")?;
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if read_i64(path).is_some_and(|value| matches!(value, 2 | 3)) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "fan reset action was written but {} did not return an automatic/reset state",
                path.display()
            )
            .into());
        }
        thread::sleep(Duration::from_millis(50));
    }
}

fn parse_curve(fan: Fan, text: &str, require_monotonic: bool) -> Result<Curve> {
    let parts = text.split(',').collect::<Vec<_>>();
    if parts.len() != POINTS {
        return Err(format!("fan curve must contain exactly {POINTS} points").into());
    }

    let mut pwm = [0; POINTS];
    let mut temp = [0; POINTS];
    let mut previous_temp = 0;
    let mut previous_pwm = 0;
    for (index, part) in parts.iter().enumerate() {
        let (temperature, duty) = part
            .split_once(':')
            .ok_or_else(|| format!("invalid point {part:?}; expected TEMPERATURE:PWM"))?;
        let temperature = temperature
            .trim()
            .trim_end_matches(['c', 'C'])
            .parse::<u8>()?;
        let duty_text = duty.trim();
        let duty = if let Some(percent) = duty_text.strip_suffix('%') {
            let percent = percent.parse::<u8>()?;
            if percent > 100 {
                return Err(format!("PWM percentage at point {} exceeds 100", index + 1).into());
            }
            percent_to_pwm(percent)
        } else {
            duty_text.parse::<u8>()?
        };

        if require_monotonic && index > 0 && temperature < previous_temp {
            return Err(format!("temperature decreases at point {}", index + 1).into());
        }
        if require_monotonic && index > 0 && duty < previous_pwm {
            return Err(format!("PWM decreases at point {}", index + 1).into());
        }
        temp[index] = temperature;
        pwm[index] = duty;
        previous_temp = temperature;
        previous_pwm = duty;
    }
    Ok(Curve {
        fan,
        pwm,
        temp,
        mode: 1,
    })
}

fn find_root() -> Result<PathBuf> {
    sorted_dirs("/sys/class/hwmon")
        .into_iter()
        .find(|path| read_trim(path.join("name")).as_deref() == Some("asus_custom_fan_curve"))
        .ok_or_else(|| "kernel does not export asus_custom_fan_curve".into())
}

fn supported_fans(root: &Path) -> Vec<Fan> {
    FANS.into_iter()
        .filter(|fan| root.join(format!("pwm{}_enable", fan.channel())).exists())
        .collect()
}

fn require_supported(root: &Path, fan: Fan) -> Result<()> {
    if root.join(format!("pwm{}_enable", fan.channel())).exists() {
        Ok(())
    } else {
        Err(format!("{} fan curve is not exported", fan.name()).into())
    }
}

fn snapshot_all(root: &Path) -> Result<Vec<Curve>> {
    supported_fans(root)
        .into_iter()
        .map(|fan| Curve::read(root, fan))
        .collect()
}

fn restore_all(root: &Path, curves: &[Curve]) -> Result<()> {
    // A disable on one channel can reset all channels. Restore automatic
    // curves first and custom curves last, matching the kernel/asusctl lifecycle.
    for curve in curves.iter().filter(|curve| curve.mode != 1) {
        write_curve(root, curve)?;
    }
    for curve in curves.iter().filter(|curve| curve.mode == 1) {
        write_curve(root, curve)?;
    }
    Ok(())
}

fn write_curve(root: &Path, curve: &Curve) -> Result<()> {
    write_curve_inner(root, curve, true)
}

fn write_curve_inner(root: &Path, curve: &Curve, write_mode: bool) -> Result<()> {
    let channel = curve.fan.channel();
    let timeout = Duration::from_secs(2);

    // Armoury and the Linux asus-wmi fan ABI use the same logical order:
    // all eight PWM values, all eight temperatures, then the enable state.
    // write path was verified on hardware.
    for (index, pwm) in curve.pwm.iter().enumerate() {
        write_value_checked(
            root.join(format!("pwm{channel}_auto_point{}_pwm", index + 1)),
            &pwm.to_string(),
            timeout,
        )?;
    }
    for (index, temp) in curve.temp.iter().enumerate() {
        write_value_checked(
            root.join(format!("pwm{channel}_auto_point{}_temp", index + 1)),
            &temp.to_string(),
            timeout,
        )?;
    }
    if write_mode {
        write_value_checked(
            root.join(format!("pwm{channel}_enable")),
            &curve.mode.to_string(),
            timeout,
        )?;
    }
    Ok(())
}

fn read_u8(path: PathBuf) -> Result<u8> {
    let value = read_i64(&path).ok_or_else(|| format!("cannot read {}", path.display()))?;
    u8::try_from(value)
        .map_err(|_| format!("{} contains out-of-range value {value}", path.display()).into())
}

fn percent_to_pwm(percent: u8) -> u8 {
    ((u16::from(percent) * 255 + 50) / 100) as u8
}

fn pwm_to_percent(pwm: u8) -> u8 {
    (u16::from(pwm) * 100 / 255) as u8
}

fn mode_name(mode: u8) -> &'static str {
    match mode {
        1 => "custom",
        2 => "automatic",
        3 => "reset-defaults action",
        _ => "unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_percent_curve() {
        let curve = parse_curve(
            Fan::Cpu,
            "30C:0%,40C:10%,50C:20%,60C:30%,70C:40%,80C:50%,90C:75%,100C:100%",
            true,
        )
        .unwrap();
        assert_eq!(curve.temp, [30, 40, 50, 60, 70, 80, 90, 100]);
        assert_eq!(curve.pwm, [0, 26, 51, 77, 102, 128, 191, 255]);
        assert_eq!(curve.mode, 1);
    }

    #[test]
    fn rejects_wrong_point_count_and_decreasing_values() {
        assert!(parse_curve(Fan::Cpu, "30:10,40:20", true).is_err());
        assert!(
            parse_curve(
                Fan::Cpu,
                "30:10,40:20,39:30,60:40,70:50,80:60,90:70,100:80",
                true
            )
            .is_err()
        );
        assert!(
            parse_curve(
                Fan::Cpu,
                "30:10,40:20,50:19,60:40,70:50,80:60,90:70,100:80",
                true
            )
            .is_err()
        );
        assert!(
            parse_curve(
                Fan::Mid,
                "40:17,46:89,46:89,58:142,58:142,62:193,62:193,55:193",
                false,
            )
            .is_ok()
        );
    }

    #[test]
    fn percentage_conversion_matches_kernel_scale() {
        assert_eq!(percent_to_pwm(65), 166);
        assert_eq!(pwm_to_percent(168), 65);
    }
}
