fn main() {
    if let Err(error) = armoury_linux_probe::run(std::env::args().skip(1).collect()) {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}
