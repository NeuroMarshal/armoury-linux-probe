# Armoury Crate: Hardware Map

## Main Components

| Component | Purpose |
| --- | --- |
| `asus_framework` | Device discovery, transport merging, and startup of the required SDK |
| `UnifyScanner.dll` | Unify/Omni HID commands: topology, serial, connection status, and WDL |
| `AuraPlugin.dll` | Laptop lighting: controller, effects, zones, and power |
| `NativeGamingCenterHelper.dll` | ASUS WMI access through `ATKACPI` |
| `ThrottlePlugin.dll` | Performance profiles, CPU/GPU tuning, and fans |
| `GPUControlLibrary.dll` | NVIDIA, AMD, and Intel vendor operations |
| `UtilityPlugin.dll`, `UtilityNativeGamingCenterHelper.dll` | Display/system WMI controls and the external OD adapter |
| `CustomHotkeyPlugin.dll` | Custom-key layout, assignments, and SmartWheel |
| `GameVisualPlugin.dll`, AsusSplendid | GameVisual, EyeCare, and the HDR process backend |
| `ScenarioProfilePlugIn.dll`, `MonitorPlugin.dll` | Profile routing, restore snapshots, events, and telemetry |
| `AacAIOFanHal_x64.dll` | AIO pump/fan, sensors, LCD, and storage |
| `Aac3572MbHal_x64.exe` | Motherboard SMBus/EC3572 and USB controllers |
| DRAM HAL, `CTI_SMBUS_SDK_X64` | DRAM discovery and RGB register writers |
| M.2/external-storage HAL packages | Patriot, ENE, JMicron, WD D50/AN1500/P40 |
| XTU, Ryzen SDK, NVAPI, and ADL | Vendor CPU/GPU tuning backends |
| `DeviceWhiteList.ini`, package configuration | Mapping between PIDs, SDKs, and transport variants |

Section map:

| Modules | Contents |
| ---: | --- |
| `1–3` | Device discovery, platform identity, ASUS WMI/ACPI, and Aura |
| `4–6` | Performance recipes, P/E cores, fans, Whisper, and core controls |
| `7–9` | Intel, AMD, and GPU tuning |
| `10–12` | GPU modes/eGPU, display, hotkeys, and SmartWheel |
| `13–16` | AIO, motherboard, DRAM, M.2, and external storage |
| `17–18` | Matrix/Slash/TUF and scenario restore |
| `19` | Runtime capability model and remaining boundaries |

---

## Module 1. Device Discovery and Transport Selection

### 1. Data Sources

| Source | Data obtained |
| --- | --- |
| Standard USB enumeration | VID, PID, instance ID, and serial when available |
| Bluetooth | VID and PID |
| Unify/Omni HID | Dongle PID, child PID, device serial, dongle serial, Base Container ID, status, and WDL |
| `view/<model>/config.ini` | SDK type and related PIDs for USB, LE Audio, Bluetooth, and dongle transports |
| Device-specific SDK/HAL | Hardware capabilities and commands for the specific controller |

Minimum runtime model:

```text
PhysicalEndpoint
    vid
    pid
    transport          USB | LE_AUDIO | BT | DG
    device_path?
    device_serial?
    dongle_serial?
    base_container_id?
    usage?
    usage_page?
    report_id?
    input_report_length?
    output_report_length?

LogicalDevice
    related_pid[]
    endpoint[]
    active_endpoint?
    device_type
```

A `PhysicalEndpoint` represents one discovered interface.
A `LogicalDevice` merges multiple transports belonging to the same device.

A PID alone is insufficient to distinguish two identical wireless devices.
USB/Unify additionally uses:

```text
device serial
dongle serial
Base Container ID
```

### 2. Standard USB and Bluetooth Devices

#### 2.1. USB

USB enumeration reads the Windows hardware IDs and returns:

```text
vidpid
deviceSN?
dongleSN?
```

Empty serial fields are omitted.

Unify scanner results are merged into the same USB list. A Unify child device
therefore appears as a standard entry with its own PID and two additional
identifiers:

```text
deviceSN = child device serial
dongleSN = receiving dongle serial
```

#### 2.2. Bluetooth

The Bluetooth device address is extracted from the hardware ID after `\DEV_` as
`12` hexadecimal characters. VID and PID are read from:

```text
HKLM\SYSTEM\CurrentControlSet\Services\BTHPORT\Parameters\Devices\<address>
    VID
    PID
    Name
```

The framework's Bluetooth entry contains only:

```text
vidpid
```

The serial and dongle serial are not propagated through this path.

#### 2.3. ASUS PID Normalization

The input `vidpid` string is parsed as follows:

```text
vid = first 4 hexadecimal characters

if vid == "0B05":
    pid_text = remaining characters
else:
    pid_text = complete vidpid string

model_number = decimal(parse_hex(pid_text))
```

`model_number` is used as the directory name:

```text
view/<model_number>
```

Serial values are passed through unchanged.

### 3. Unify/Omni HID discovery

#### 3.1. Interface Enumeration

For each HID interface, the following values are read:

```text
Vendor ID
Product ID
Usage
Usage Page
Base Container ID
device path
report ID
Input report length
Output report length
```

Sequence:

```text
enumerate HID interfaces
    -> open device path for overlapped read/write
    -> read HID attributes
    -> read preparsed descriptor
    -> read HID caps
    -> determine report ID
    -> group interfaces by physical container
```

The report ID comes from the HID descriptor of the selected interface. The scanner
checks capabilities in the following order:

1. Output button caps.
2. Input button caps.
3. Value caps.

Normalized selection:

```text
function select_report_id(caps):
    if output button caps is not empty:
        return first output button cap.ReportID

    if input button caps is not empty:
        return first input button cap.ReportID

    if value caps is not empty:
        return first value cap.ReportID

    return None
```

The first command byte must not be hard-coded as `0x5D`: below it is denoted by
`RID` and filled with the report ID of the specific endpoint.

#### 3.2. Interface Roles

| Role code | Device |
| ---: | --- |
| `0xFF02` | Unify dongle |
| `0xFFC2` | Alternate dongle interface |
| `0xFF00` | Keyboard |
| `0xFFC0` | Alternate keyboard interface |
| `0xFF01` | Mouse |
| `0xFFC1` | Alternate mouse interface |

After classification, the response parser uses separate internal roles:

| Parser role | Device |
| ---: | --- |
| `1` | Dongle |
| `2` | Keyboard |
| `3` | Mouse |

The `0xFFxx` role code and parser role `1..3` are separate values.

After USB hotplug, Unify topology is read again after a `250 ms` delay.

If the source of the `0xFFxx` role code is unavailable, the endpoint can be
identified with read-only requests:

```text
group HID interfaces by Base Container ID

for each interface in group:
    send topology request RID A0 00 00 00

    if a valid RID A0 00 response is received:
        classify interface as dongle
        parse child selectors
        stop probing topology in this group

for each child interface selected by topology:
    send keyboard status request
    send mouse status request

    if only RID 12 03 response is valid:
        classify as keyboard

    if only RID 12 00 02 response is valid:
        classify as mouse

    if neither or both are valid:
        keep the interface unresolved
```

These commands only read state. An invalid prefix, timeout, or transport error
does not confirm the role.

### 4. Unify HID Report Format

The examined scanner reads and writes reports with a length of `65 bytes`.

```text
byte 0      report ID
bytes 1..n command
rest        zero padding to 65 bytes
```

Output is sent through an overlapped HID write. Input is likewise read as a
65-byte report.

The length `65` applies to the examined implementation. Before using an endpoint,
its input/output report lengths must be checked against the HID descriptor. A
report shorter than the packet layout in use is rejected.

Normalized builder:

```text
function build_report(report_length, prefix):
    require report_length >= prefix.length

    report = zeroes(report_length)
    report[0..prefix.length] = prefix
    return report
```

### 5. Unify Commands

`RID` is the report ID of the selected endpoint. All remaining bytes are `00`.

| Operation | Bytes `0..4` |
| --- | --- |
| Dongle topology | `RID A0 00 00 00` |
| Dongle serial | `RID A1 00 00 00` |
| Keyboard serial, initial page | `RID 12 14 02 00` |
| Keyboard serial, continuation | `RID 12 14 01 00` |
| Mouse serial, initial page | `RID 12 12 02 00` |
| Mouse serial, continuation | `RID 12 12 01 00` |
| Keyboard connection status | `RID 12 03 00 00` |
| Mouse connection status | `RID 12 00 02 00` |
| Keyboard WDL | `RID 12 07 00 00` |
| Mouse WDL | `RID 12 00 07 00` |

Example of a complete topology request with `RID = 0x5D`:

```text
5D A0 00 00 00 00 00 00 00 00 00 00 00 00 00 00
00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
00
```

### 6. Response Validation

Every response is first checked for:

```text
response[0] == endpoint.report_id
```

There is no transaction ID or sequence number. A response is matched to its request
using four properties:

```text
endpoint
report ID
device role
command prefix
```

No more than one command is in flight on a given endpoint.

| Operation | Validated prefix | Fields | Minimum length |
| --- | --- | --- | ---: |
| Dongle topology | `RID A0 00` | count at `3..4`, entries from `5` | `5 + count * 4` |
| Dongle serial | `RID A1 00` | ASCII `5..16` | `17` |
| Keyboard serial | `RID 12 14`, byte `3` is `01` or `02` | ASCII `5..16` | `17` |
| Mouse serial | `RID 12 12`, byte `3` is `01` or `02` | ASCII `5..16` | `17` |
| Keyboard status | `RID 12 03` | Raw byte `5` | `6` |
| Mouse status | `RID 12 00 02` | Raw byte `5` | `6` |
| Keyboard WDL | `RID 12 07` | Byte `5` | `6` |
| Mouse WDL | `RID 12 00 07` | Byte `5` | `6` |

Bytes not listed in the conditions for a specific command are not checked by the
original parser. A new implementation may validate reserved bytes only when their
value is confirmed; otherwise they are retained as raw data.

Safe transaction:

```text
function transact(endpoint, request, expected_prefix, minimum_length):
    lock endpoint
    arm input read

    if write(request) failed:
        return TransportError

    until deadline:
        response, transferred = read()

        if read failed:
            return TransportError

        if transferred < 1:
            continue

        if response[0] != endpoint.report_id:
            continue

        if response does not match expected_prefix:
            continue

        if transferred < minimum_length:
            return MalformedResponse

        return Success(response[0..transferred])

    return Timeout
```

### 7. Dongle topology

Request:

```text
RID A0 00 00 00
```

Response:

| Offset | Size | Field |
| ---: | ---: | --- |
| `0` | 1 | RID |
| `1` | 1 | `A0` |
| `2` | 1 | `00` |
| `3..4` | 2 | `entry_count`, little-endian `u16` |
| `5 + 4*i` | 2 | `child_pid`, little-endian `u16` |
| `7 + 4*i` | 1 | `selector_a` |
| `8 + 4*i` | 1 | `selector_b` |

Bounds check for a 65-byte report:

```text
5 + entry_count * 4 <= 65
entry_count <= 15
```

Parsing:

```text
function parse_topology(response, group_interfaces):
    require response.length >= 5
    require response[0..2] == [RID, A0, 00]

    count = read_u16_le(response[3..5])
    require 5 + count * 4 <= response.length

    children = []

    for i in 0..count:
        base = 5 + i * 4

        child_pid = read_u16_le(response[base..base + 2])
        selector_a = response[base + 2]
        selector_b = response[base + 3]

        for interface in group_interfaces:
            if interface.role_code == 0xFFC2:
                continue

            if interface.report_id == selector_a
               or interface.report_id == selector_b:
                child = copy(interface)
                child.pid = child_pid
                child.selector_a = selector_a
                child.selector_b = selector_b
                children.append(child)

    return children
```

`child_pid` from the topology response replaces the PID of the matched child interface.

`selector_b` participates in report-ID matching. No other purpose has been
confirmed.

Example of a valid response:

```text
entry_count = 1
child_pid   = 0x1234
selector_a  = 0x5D
selector_b  = 0x6E
```

```text
5D A0 00 01 00 34 12 5D 6E 00 00 00 00 00 00 00
00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
00
```

### 8. Serial number

#### 8.1. Format

The serial occupies exactly:

```text
response[5..16] = 12 ASCII bytes
```

There is no hexadecimal, UTF-16, or byte-order conversion.

Normalized parser:

```text
require response.length >= 17
serial_raw = response[5..17]
serial = ASCII(serial_raw up to the first 00)
```

#### 8.2. Dongle

The dongle performs one request:

```text
RID A1 00 00 00
```

The dongle has no continuation request.

#### 8.3. Keyboard and Mouse

The first request uses page `2`:

```text
keyboard: RID 12 14 02 00
mouse:    RID 12 12 02 00
```

Page `1` is requested if the result equals one of the sentinel values:

```text
FF FF FF FF FF FF FF FF FF FF FF FF
01 00 00 00 00 00 00 00 00 00 00 00
```

Continuation:

```text
function read_peripheral_serial(endpoint, kind):
    serial = read_page(endpoint, kind, page=2)

    if serial == [FF; 12]
       or serial == [01, 00, 00, 00, 00, 00,
                     00, 00, 00, 00, 00, 00]:
        serial = read_page(endpoint, kind, page=1)

    return serial
```

Page `1` replaces page `2`. The two pages are not concatenated. There is no
further request after page `1`.

Example keyboard response with serial `ABC123456789`:

```text
5D 12 14 02 00 41 42 43 31 32 33 34 35 36 37 38
39 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
00
```

### 9. Connection Status and WDL

#### 9.1. Keyboard status

```text
request:
RID 12 03 00 00

result:
status_raw = response[5]
```

The value is retained without conversion. The status enum has not been established.

#### 9.2. Mouse status

```text
request:
RID 12 00 02 00

raw = response[5]
normalized = (raw == 0) ? 255 : 1
```

No confirmed names are available for states `1` and `255`. The API should retain
`raw` separately from the normalized value.

#### 9.3. WDL

```text
keyboard request:
RID 12 07 00 00

mouse request:
RID 12 00 07 00

wdl = response[5] == 1
```

Any value other than `1` becomes `false`. This response does not distinguish
`disabled`, `unsupported`, and an unknown code.

### 10. Timeouts and Follow-up Requests

Observed values:

| Stage | Value |
| --- | ---: |
| Wait for read startup | `50 ms` |
| Wait for overlapped write | `1000 ms` |
| Polling interval | `10 ms` |
| Normal polling limit | `200` iterations |
| Normal response timeout | approximately `2000 ms` |
| Delay before topology rescan | `250 ms` |

There is no automatic resend after a timeout. The only follow-up request is
serial page `1` after a sentinel value.

The transaction result is divided into:

```text
Success
TransportError
Timeout
MalformedResponse
```

The original WDL branch uses inconsistent polling limits and final checks for the
keyboard and mouse. These should not be carried over; both commands use a common
transaction implementation and one deadline.

### 11. Transport Merging

For a discovered ASUS PID, the following file is read:

```text
view/<model_number>/config.ini
    [ArmourySDK]
```

Fields affecting discovery:

| Field | Meaning |
| --- | --- |
| `ArmourySocketServer=true` | Allows the framework to load the device |
| `ServiceVersion` | Indicates that a model service is installed for the device |
| `ForceLoading=true` | Allows loading without a physically discovered PID |
| `DeviceType` | Selects the device-specific SDK |
| `USB` | Wired-mode PID |
| `LEAUDIO` | PID LE Audio |
| `BT` | PID Bluetooth |
| `DG` | PID dongle |
| `AutoReload=1` | The service can be restarted automatically |
| `ReloadS3=0` | The service does not undergo the normal restart on resume |

`USB`, `LEAUDIO`, `BT`, and `DG` form `related_pid[]`.

Priority:

| Transport | Value | Priority |
| --- | ---: | ---: |
| `DEFAULT` | `0` | Internal fallback state |
| `USB` | `1` | 1 |
| `LEAUDIO` | `2` | 2 |
| `BT` | `3` | 3 |
| `DG` | `4` | 4 |

Effective order:

```text
USB > LE Audio > Bluetooth > dongle
```

Algorithm:

```text
function select_transport(logical_device):
    candidates = connected endpoints
                 whose PID is present in related_pid[]

    if candidates is empty:
        return None

    return candidate with the smallest transport value
```

When the result changes:

```text
if old endpoint exists:
    stop old model service
    close old transport

active_endpoint = selected endpoint

if active_endpoint exists:
    open new transport
    start model service
    read runtime capabilities again
```

Only one transport of a `LogicalDevice` is active at a time.

### 12. Hotplug and Resume

Hotplug events are processed sequentially:

```text
receive event
    -> normalize VID/PID
    -> identify physical instance
    -> update endpoint set
    -> rebuild affected LogicalDevice
    -> select transport again
```

Opposite events for the same instance may be coalesced in the queue. An entry
with the same PID but a different serial, dongle serial, or Base Container ID
belongs to a different instance and is not removed.

After resume:

```text
close stale HID handles
enumerate USB, Bluetooth and Unify again
rebuild LogicalDevice objects
select active transports again
open transports
read runtime capabilities again
restore user state only after capability discovery
```

### 13. Complete Algorithm

```text
function discover_devices():
    endpoints = []

    endpoints += enumerate_usb()
    endpoints += enumerate_bluetooth()

    for unify_group in enumerate_unify_hid():
        dongle = find_dongle_interface(unify_group)

        if dongle is None:
            continue

        topology = transact(
            dongle,
            build_report(
                dongle.output_report_length,
                [dongle.rid, 0xA0, 0x00, 0x00, 0x00]
            ),
            expected_prefix = [dongle.rid, 0xA0, 0x00],
            minimum_length = 5
        )

        children = parse_topology(topology, unify_group.interfaces)
        dongle_serial = read_dongle_serial(dongle)

        for child in children:
            if child is keyboard:
                serial = read_keyboard_serial(child)
                status = read_keyboard_status(child)
                wdl = read_keyboard_wdl(child)

            else if child is mouse:
                serial = read_mouse_serial(child)
                status = read_mouse_status(child)
                wdl = read_mouse_wdl(child)

            endpoints.append({
                vid,
                child.pid,
                transport = DG,
                device_path = child.path,
                device_serial = serial,
                dongle_serial,
                base_container_id = child.container,
                report_id = child.rid,
                status,
                wdl
            })

    logical_devices = []

    for endpoint in endpoints:
        model_number = normalize_pid(endpoint)
        config = read_model_config(model_number)

        if config.ArmourySocketServer != true
           or config.ServiceVersion is absent:
            continue

        logical = find matching LogicalDevice using:
            config.related_pid
            endpoint.device_serial
            endpoint.dongle_serial
            endpoint.base_container_id

        logical.endpoint.append(endpoint)

    for logical in logical_devices:
        logical.active_endpoint = select_transport(logical)
        open logical.active_endpoint
        load device-specific backend
        read runtime capabilities

    return logical_devices
```

### 14. Unresolved Values

| Field | Known part | Unresolved part |
| --- | --- | --- |
| Unify role codes `0xFFxx` | Values and corresponding device roles; the role can be verified with read-only commands | Exact HID-record field from which the scanner obtains the role code |
| Report length | The examined scanner uses `65 bytes` | Whether the length is universal across other receiver generations |
| `selector_b` | Offset and participation in report-ID matching | Separate purpose |
| Keyboard status | Raw `response[5]` | Value enum |
| Mouse status | Raw byte and conversion `0 -> 255`, nonzero `-> 1` | State names |
| WDL | `response[5] == 1` | Distinction between disabled and unsupported |
| Unify responses | Parser-valid layouts | Hardware capture from a real receiver |

---

## Module 2. Platform Identification and ASUS WMI/ACPI

### 1. Identification Layers

| Identifier | Source | Use |
| --- | --- | --- |
| System/model name | SMBIOS Type 2, DMI `product_name` | Computer model identification |
| Baseboard name | SMBIOS Type 2, DMI `board_name` | Selection of the model-specific profile |
| Product line | ASUS OEM SMBIOS Type 40 `PRODUCT_LINE` | Motherboard, desktop, notebook, mini PC, and other classes |
| Product SKU | ASUS OEM SMBIOS Type 40 `PRODUCT_SKU` | PRIME, ROG, TUF, ROG Strix, ProArt |
| Sub-brand | Derived from `PRODUCT_SKU` | ASUS, ROG, TUF, or PROART |
| Firmware product type | `DSTS(0x00130021)` | Runtime classification of a gaming platform |
| VID/PID | USB or HID descriptor | Specific external or integrated interface |

Model name, product line, and WMI product type do not replace runtime capability
probing. The Device ID is checked separately for every WMI function.

Normalized separation:

```text
PlatformIdentity
    sys_vendor
    product_name
    board_name
    board_serial?
    product_line?
    product_sku?
    subbrand?
    manufacture_year?
    oem_features_raw?
    firmware_product_type?

FirmwareCapability
    device_id
    present
    raw_status
    value?

PlatformPolicy
    board_name
    cpu_vendor
    cpu_name
    gpu_device_id
    gpu_subsystem_id
    limits
    defaults
    dependencies
```

### 2. Reading SMBIOS

Windows path:

```text
size = GetSystemFirmwareTable('RSMB', 0, NULL, 0)
buffer = allocate(size)
GetSystemFirmwareTable('RSMB', 0, buffer, size)
```

The returned buffer begins with a packed header:

| Offset | Size | Field |
| ---: | ---: | --- |
| `0` | 1 | `Used20CallingMethod` |
| `1` | 1 | SMBIOS major version |
| `2` | 1 | SMBIOS minor version |
| `3` | 1 | DMI revision |
| `4..7` | 4 | Length of `SMBIOSTableData`, little-endian `u32` |
| `8` | `Length` | First SMBIOS structure |

On Linux, the raw DMI table is available without this Windows header:

```text
/sys/firmware/dmi/tables/DMI
```

SMBIOS structures are traversed sequentially:

```text
offset +0      SMBIOS type
offset +1      length of formatted area
offset +2..3   handle
offset +length start of string area
```

The next structure begins after the two zero bytes terminating
string area:

```text
00 00
```

Safe traversal:

```text
function walk_smbios(table):
    offset = first_structure

    while offset + 4 <= table.length:
        type = table[offset]
        formatted_length = table[offset + 1]

        require formatted_length >= 4
        require offset + formatted_length <= table.length

        formatted = table[offset .. offset + formatted_length]
        strings_start = offset + formatted_length
        strings_end = find_double_zero(table, strings_start)

        require strings_end exists

        yield type, formatted, table[strings_start .. strings_end]
        offset = strings_end + 2
```

Structures used:

| SMBIOS type | Fields | Use |
| ---: | --- | --- |
| `0` | BIOS vendor and version | BIOS diagnostics |
| `2` | Manufacturer, Product Name, Serial Number | ASUS manufacturer, model/board name, and motherboard serial |
| `3` | Chassis/Enclosure Type | Legacy desktop/notebook distinction |
| `40` | ASUS OEM entries | Product line, SKU, year, and feature flags |

ASUS check:

```text
uppercase(Type2.Manufacturer) contains "ASUSTEK COMPUTER INC."
```

The model/baseboard name comes from `Type2.ProductName`.

Linux uses the equivalent DMI fields:

```text
/sys/class/dmi/id/sys_vendor
/sys/class/dmi/id/product_name
/sys/class/dmi/id/board_name
/sys/class/dmi/id/board_serial
```

### 3. ASUS OEM SMBIOS Type 40

#### 3.1. Format

In Type 40:

```text
byte 4 = entry_count
byte 5 = start of the first entry
```

Each entry:

| Relative offset | Size | Field |
| ---: | ---: | --- |
| `+0` | 1 | Length of the current entry |
| `+1..2` | 2 | Referenced handle, little-endian `u16` |
| `+3` | 1 | Referenced offset |
| `+4` | 1 | Index of the ASCII string containing the field name |
| `+5` | entry-dependent | Binary value |

Next entry:

```text
next = current + entry_length
```

An SMBIOS string index starts at `1`; the value `0` means no string is present.
The index refers to the string area of the same Type 40 structure.

Parser:

```text
function parse_asus_type40(structure):
    require structure.formatted_length >= 5

    count = structure.formatted[4]
    offset = 5
    values = {}

    for i in 0..count:
        require offset + 5 <= structure.formatted_length

        entry_length = structure.formatted[offset]
        require entry_length >= 5
        require offset + entry_length <= structure.formatted_length

        name_index = structure.formatted[offset + 4]
        name = smbios_string(name_index)
        value = structure.formatted[
            offset + 5 .. offset + entry_length
        ]

        values[name] = value
        offset += entry_length

    return values
```

Known entries:

| Name | Size | Format |
| --- | ---: | --- |
| `PRODUCT_LINE` | `1 byte` | Raw product-line code |
| `PRODUCT_SKU` | `1 byte` | Raw SKU code |
| `YEAR` | `2 bytes` | Little-endian `u16` |
| `FEATURES` | `4 bytes` | Little-endian `u32` bitfield |

#### 3.2. Product code

```text
product_code = PRODUCT_LINE + 10 * PRODUCT_SKU
```

Reverse conversion:

```text
product_line = product_code % 10
product_sku  = product_code / 10
```

If Type 40 is found but a required value is absent, the ASUS parser
uses:

```text
99 = Unknown
```

#### 3.3. Product line

| Code | Product line |
| ---: | --- |
| `0` | Motherboard |
| `1` | Server |
| `2` | WS |
| `3` | AIO |
| `4` | Desktop |
| `5` | Notebook |
| `6` | Mini PC |
| Other | Unknown |

#### 3.4. Product SKU

| Code | Product SKU |
| ---: | --- |
| `0` | PRIME |
| `1` | ROG |
| `2` | TUF |
| `3` | TUF-Gaming |
| `4` | ROG-Strix |
| `5` | XU |
| `6` | Pro |
| `7` | ProArt |
| Other | Unknown |

#### 3.5. Sub-brand

| SKU code | Sub-brand |
| --- | --- |
| `0`, `5`, `6` | ASUS |
| `1`, `4` | ROG |
| `2`, `3` | TUF |
| `7` | PROART |
| Other | UNKNOWN |

#### 3.6. Year and Feature Flags

```text
manufacture_year = read_u16_le(YEAR)
features_raw     = read_u32_le(FEATURES)
```

Confirmed uses of the low byte of `FEATURES`:

| Mask | Use |
| ---: | --- |
| `0x04` | Adds the logical component `GameFirst` |
| `0x0A` | May allow a motherboard record together with the MB detector result |

The remaining bits are retained as a raw OEM bitfield.

### 4. Motherboard Serial Restriction

The legacy ASUS getter returns `Type2.SerialNumber` only under two conditions:

```text
Type2.Manufacturer == "ASUSTEK COMPUTER INC." case-insensitively
Type3.EnclosureType == 3
```

`EnclosureType = 3` represents a desktop chassis. This branch is not a
universal way to obtain a laptop serial.

For Linux platform identity, the available DMI field `board_serial` is used, but
its presence and stability are checked separately.

### 5. WMI/ACPI Backend Selection

#### 5.1. Windows ACPI nodes

| Detection result | Instance ID | Backend |
| ---: | --- | --- |
| `0` | No matches | ASUS notebook WMI interface is absent |
| `1` | Contains `ACPI\ATK0100` | Legacy ATK ACPI |
| `2` | Begins with `ACPI\PNP0C14\ATK` | New notebook WMI |

The raw notebook backend is opened for type `2`:

```text
\\.\ATKACPI
```

Open parameters:

```text
GENERIC_READ | GENERIC_WRITE
FILE_SHARE_READ | FILE_SHARE_WRITE
OPEN_EXISTING
```

#### 5.2. ASUS WMI GUID

Management interface for `DSTS` and `DEVS`:

```text
97845ED0-4E6D-11DE-8A39-0800200C9A66
```

Notebook event/configuration interface:

```text
0B3CBB35-E3C2-45ED-91C2-4C5A6D195D1C
```

The second GUID does not replace the management GUID when calling `DSTS` or `DEVS`.

Linux scalar mapping:

```text
DSTS(device_id)
    -> asus_wmi_evaluate_method(DSTS, device_id, 0)

DSTS(device_id, index)
    -> asus_wmi_evaluate_method(DSTS, device_id, index)

DEVS(device_id, value)
    -> asus_wmi_evaluate_method(DEVS, device_id, value)
```

#### 5.3. Desktop WMI class

The desktop/AIO/motherboard backend uses:

```text
namespace = root\WMI
class     = ASUSManagement
instance  = ASUSManagement.InstanceName="ACPI\\PNP0C14\\ASUSWMI_0"
```

Checking for `ASUSManagement` confirms that the desktop backend exists,
but not that it supports a particular Device ID.

### 6. Raw `ATKACPI` transport

All multibyte fields below are little-endian.

Request envelope:

| Offset | Size | Field |
| ---: | ---: | --- |
| `0x00` | 4 | ACPI method as a FourCC |
| `0x04` | 4 | Payload length in bytes |
| `0x08` | `N` | Payload |

Windows call:

```text
DeviceIoControl(
    handle       = \\.\ATKACPI,
    ioctl        = 0x22240C,
    input        = request,
    input_length = 8 + payload_length,
    output       = caller buffer
)
```

Methods:

| Method | FourCC dword | Bytes in memory | Purpose |
| --- | ---: | --- | --- |
| `DSTS` | `0x53545344` | `44 53 54 53` | Read status/capability |
| `DEVS` | `0x53564544` | `44 45 56 53` | Write control value |

The envelope contains no model ID, checksum, or protocol version.

### 7. `DSTS`

#### 7.1. Scalar read

Request size:

```text
12 bytes
```

Layout:

| Offset | Size | Field |
| ---: | ---: | --- |
| `0x00` | 4 | `DSTS` |
| `0x04` | 4 | Payload length `4` |
| `0x08` | 4 | Device ID |

Wire form:

```text
44 53 54 53 04 00 00 00 II II II II
```

Normalized call:

```text
raw_status = DSTS(device_id)
```

The standard scalar caller takes the first `4 bytes` of the response as a little-endian
`u32`.

#### 7.2. Indexed read

Request size:

```text
16 bytes
```

Layout:

| Offset | Size | Field |
| ---: | ---: | --- |
| `0x00` | 4 | `DSTS` |
| `0x04` | 4 | Payload length `8` |
| `0x08` | 4 | Device ID |
| `0x0C` | 4 | Index |

Wire form:

```text
44 53 54 53 08 00 00 00 II II II II XX XX XX XX
```

Example:

```text
DSTS(device_id=0x0012007B, index=3)
```

```text
44 53 54 53 08 00 00 00 7B 00 12 00 03 00 00 00
```

#### 7.3. Multi-dword response

Some Device IDs return up to four `u32` values:

```text
word0 = read_u32_le(response[0..4])
word1 = read_u32_le(response[4..8])
word2 = read_u32_le(response[8..12])
word3 = read_u32_le(response[12..16])
```

Each field is read only when the actual response is long enough.
A multi-dword response must not be truncated automatically to `word0`.

### 8. `DEVS`

#### 8.1. Scalar write

Request size:

```text
16 bytes
```

Layout:

| Offset | Size | Field |
| ---: | ---: | --- |
| `0x00` | 4 | `DEVS` |
| `0x04` | 4 | Payload length `8` |
| `0x08` | 4 | Device ID |
| `0x0C` | 4 | Value |

Wire form:

```text
44 45 56 53 08 00 00 00 II II II II VV VV VV VV
```

Example:

```text
DEVS(device_id=0x00120075, value=2)
```

```text
44 45 56 53 08 00 00 00 75 00 12 00 02 00 00 00
```

#### 8.2. Write with Two Arguments

Request size:

```text
20 bytes
```

Layout:

| Offset | Size | Field |
| ---: | ---: | --- |
| `0x00` | 4 | `DEVS` |
| `0x04` | 4 | Payload length `12` |
| `0x08` | 4 | Device ID |
| `0x0C` | 4 | Value |
| `0x10` | 4 | Argument |

Wire form:

```text
44 45 56 53 0C 00 00 00
II II II II VV VV VV VV AA AA AA AA
```

#### 8.3. Block write

For a binary command:

```text
payload = device_id_le32 || data[n]
payload_length = 4 + n
request_length = 8 + payload_length
```

```text
44 45 56 53 LL LL LL LL
II II II II DD DD DD DD ...
```

Scalar `asus_wmi_evaluate_method(method, arg0, arg1)` cannot represent an
arbitrary block payload. Such commands require a backend that accepts the
binary input buffer of the corresponding ASUS WMI method.

### 9. `DSTS` Validation

For scalar status:

```text
status = DSTS(device_id)

if transport failed:
    return TransportError

if response.length < 4:
    return MalformedResponse

if status == 0xFFFFFFFE:
    return Unsupported

if command uses the standard presence bit
   and (status & 0x00010000) == 0:
    return Unsupported

return {
    present = true,
    raw = status,
    value = status & 0x0000FFFF
}
```

Special values:

| Value | Meaning |
| ---: | --- |
| Transport error | WMI/ACPI call was not completed |
| `0xFFFFFFFE` | Device ID is not supported |
| `status & 0x00010000 == 0` | Standard presence bit is not set |
| `status & 0x0000FFFF` | Command-specific value |

A zero `value` with `0x00010000` set is a valid state.

The presence-bit parser applies only to Device IDs for which this layout is
confirmed. Block responses and command-specific structures are parsed
separately.

### 10. `DEVS` Validation

Transport success and firmware acceptance of the value are separate results:

```text
WriteResult
    transport_ok
    response_length
    raw_response[]
    acknowledged?
    readback?
```

Generic write:

```text
function write_device(command, value):
    response = DEVS(command.device_id, value)

    if transport failed:
        return TransportError

    acknowledgement =
        command.decode_ack(response)

    if command has readable current state:
        readback = DSTS(command.readback_id)
        validate readback with command-specific parser

    return WriteResult(response, acknowledgement, readback)
```

An exact `response == 1` check is used only by commands for which it has been
confirmed. Before reading such an acknowledgement, at least `4 bytes` are
required; the value is parsed as a little-endian `u32`.

| Function | Device ID | Check after `DEVS` |
| --- | ---: | --- |
| Thermal Policy | `0x00120075` | Requires `u32 == 1` in the examined Armoury branch |
| BIOS Whisper | `0x0012007A` | Requires `u32 == 1` |
| Dynamic Whisper enable | `0x00090022` | Requires `u32 == 1` |
| Dynamic Whisper status/control | `0x00090023` | Requires `u32 == 1` |
| VCore Offset | `0x00120076` | Requires `u32 == 1` |
| Dynamic P/E cores | `0x001200D2` | Only transport is checked |
| Fan curve CPU/GPU/System | `0x00110024`, `0x00110025`, `0x00110032` | Only transport is checked |
| Fan range | `0x00110022`, `0x00110023` | Response is logged only |
| BIOS per-core | `0x0012007B` | Only transport is checked |
| OC rule | `0x0012007D` | Only transport is checked |
| PL/PPT/STAPM/EDC/TDC/APU sPPT/Platform sPPT/fPPT | `0x001200A0..0x001200A3`, `0x001200B0`, `0x001200B1`, `0x001200C1` | Only transport is checked |
| GPU Mode 2 | `0x00120098` | Ack/readback has not been established |
| Dynamic Boost | `0x001200C0` | Ack/readback has not been established |
| NB thermal target | `0x001200C2` | Ack/readback has not been established |

A value `> 1` must not be treated as a generic transport error: for some Device IDs,
it is a command-specific status or returned value.

### 11. COM/WBEM Variant

Legacy notebook backend:

```text
namespace = root\WMI
class     = ASUSATKWMI_WMNB
instance  = ASUSATKWMI_WMNB.InstanceName="ACPI\\PNP0C14\\ATK_0"
```

`DSTS` input:

```text
method            = "DSTS"
Device_ID         = decimal string
returned property = "device_status"
```

`DEVS` input:

```text
method         = "DEVS"
Device_ID      = decimal string
Control_status = decimal string
```

Numeric arguments are passed as decimal `BSTR` values. `device_status` is read as
a signed 32-bit value from `VARIANT.lVal` and then treated as a raw `u32`.

Raw `ATKACPI`, COM/WBEM, and Linux ASUS WMI use the same Device IDs and methods,
but different transport envelopes.

### 12. Firmware product type

Request:

```text
DSTS(0x00130021)
```

Parsing:

```text
if transport failed:
    return TransportError

if status == 0xFFFFFFFE:
    return Unknown

product_type = status & 0x0000FFFF
```

| Value | Product type |
| ---: | --- |
| `1` | ROG Desktop |
| `2` | ROG Notebook |
| `3` | TUF Desktop |
| `4` | TUF Notebook |
| `5` | ROG motherboard for desktop |
| `6` | TUF motherboard for desktop |
| Other | Unknown |

Values `1..6` are considered an ASUS gaming product.

### 13. Firmware events

The Windows backend receives a firmware notification code and forwards:

```text
wParam = 0x2255
lParam = firmware notification code
```

The notification code is a change event, not a new value.

Handling:

```text
function on_firmware_event(code):
    affected_ids = event_map.get(code)

    if affected_ids is unknown:
        affected_ids = all registered volatile capability IDs

    for id in affected_ids:
        new_status = DSTS(id)

        if new_status is valid
           and new_status != cached_status[id]:
            cached_status[id] = new_status
            notify userspace
```

The same polling sequence is performed after resume. The complete
`notification code -> Device ID` table was not recovered from the examined components.

### 14. Additional Hardware Detector

The bootstrap detector combines results from SMBIOS, the motherboard HAL, DRAM,
M.2, RGB/ARGB headers, and Matrix.

Known logical records:

| Name | LightingDeviceType | Source |
| --- | ---: | --- |
| `MB` | `0x10000` | Motherboard HAL or `FEATURES & 0x0A` |
| `MB_Productline` | `0xF7F01` | Product line Type 40 |
| `GameFirst` | `0xF7F02` | `FEATURES & 0x04` |
| `MB Matrix Aura Sync` | `0x11002` | Matrix detector |
| `L_Strip` | `0x11001` | Lighting-strip detector |
| `FanXpert` | `0xF7F00` | Supported FanXpert version |
| `DRAM` | `0x70000` | ASUS or third-party DRAM detector |
| `HDD` | `0x63000` | Third-party M.2 lighting detector |
| `RGB` | `0x00000` | RGB-header detector |
| `ARGB` | `0x11000` | Addressable RGB-header detector |
| `MB_Information` | `0xF7F03` | Motherboard PPID/info |

`LightingDeviceType` is distinct from a USB device type and an ASUS WMI Device ID.

For ARGB topology, the following values are retained:

```text
device_type
LED_number
static_id?       // only for the corresponding header type
Gen2Support
```

`Gen2Support = 1` if at least one discovered ARGB header has the internal
type `2`.

The low-level SMBus/ASIO/HID commands used by individual motherboard detectors
were not recovered from the examined material.

### 15. Separate `AcpiMbif` Transport

`AcpiMbif` does not use `DSTS`, `DEVS`, or IOCTL `0x22240C`.

Windows envelope:

```text
COM server = atkexCom.axdata
method     = iAcpiMbif
input      = SAFEARRAY(VT_UI1)
output     = SAFEARRAY(VT_UI1)
```

The caller buffer is copied into a byte array, and the returned byte array is
copied back into the same buffer.

The MBIF payload format and underlying ACPI method have not been established.
Such a buffer must not be sent to the generic `DSTS`/`DEVS` backend.

### 16. Model-Specific Policy Selection

Primary key:

```text
ThrottleGear_<BaseBoardProduct>.xml
```

Linux equivalent of `BaseBoardProduct`:

```text
DMI board_name
```

Within the model profile, the variant is selected by CPU and GPU:

| Field | Format |
| --- | --- |
| CPU vendor | `INTEL`, `AMD`, or unknown |
| CPU name | Full model string |
| GPU key | `G<device_id:08X>-<subsystem_id:08X>` |

Example GPU key:

```text
G00002820-00001234
```

Separation:

```text
DSTS/HID capability:
    whether the hardware function is present
    current raw state

Model + CPU + GPU policy:
    permitted limits
    defaults
    step
    dependencies
    reboot requirement
```

Model-specific policy is required when firmware confirms a Device ID but does not
return a safe range or platform limits.

### 17. Complete Algorithm

```text
function initialize_platform():
    identity.sys_vendor = read_dmi("sys_vendor")
    identity.product_name = read_dmi("product_name")
    identity.board_name = read_dmi("board_name")
    identity.board_serial = read_optional_dmi("board_serial")

    if raw SMBIOS Type 40 is available:
        oem = parse_asus_type40(type40)

        identity.product_line = decode_product_line(oem.PRODUCT_LINE)
        identity.product_sku = decode_product_sku(oem.PRODUCT_SKU)
        identity.subbrand = decode_subbrand(oem.PRODUCT_SKU)
        identity.manufacture_year = read_u16_le(oem.YEAR)
        identity.oem_features_raw = read_u32_le(oem.FEATURES)

    transport = open ASUS WMI management interface

    if transport is available:
        status = DSTS(0x00130021)

        if status != 0xFFFFFFFE:
            identity.firmware_product_type =
                decode_product_type(status & 0xFFFF)

    policy = select profile using:
        identity.board_name
        cpu_vendor
        cpu_name
        gpu_device_id
        gpu_subsystem_id

    return identity, transport, policy
```

Capability discovery:

```text
function probe_scalar_device(id, uses_presence_bit):
    response = DSTS(id)

    if transport failed:
        return TransportError

    if response.length < 4:
        return MalformedResponse

    status = read_u32_le(response[0..4])

    if status == 0xFFFFFFFE:
        return Unsupported

    if uses_presence_bit
       and (status & 0x00010000) == 0:
        return Unsupported

    return Present(
        raw = status,
        value = status & 0xFFFF
    )
```

Scalar write:

```text
function set_scalar_device(command, value):
    require command.validate_value(value, selected_policy)

    response = DEVS(command.device_id, value)

    if transport failed:
        return TransportError

    ack = command.parse_ack(response)

    if ack explicitly indicates failure:
        return FirmwareRejected(response)

    if command.readback_id exists:
        state = DSTS(command.readback_id)
        require command.readback_matches(state, value)

    return Success(
        raw_response = response,
        acknowledged = ack,
        readback = state?
    )
```

### 18. Unresolved Values

| Area | Known part | Unresolved part |
| --- | --- | --- |
| Type 40 `FEATURES` | Size, endianness, and masks `0x04`/`0x0A` | Meaning of the remaining bits |
| `DEVS` response | Exact rules used by known callers | There is no universal acknowledgement |
| Firmware events | Notification envelope and need to repeat `DSTS` | Complete event-code-to-Device-ID table |
| `AcpiMbif` | COM byte-array envelope | Payload layout and underlying ACPI method |
| Motherboard detectors | Final records and some conditions | SMBus/ASIO/HID request/response |
| Multi-dword `DSTS` | Up to four little-endian `u32` values | Fields depend on the specific Device ID |

---

## Module 3. Aura

### 1. Aura Branches

| Branch | Transport | Primary capability source |
| --- | --- | --- |
| Modern notebook controller | HID Feature/Output report `0x5D` | Status `0x05` and runmode `0x9E` |
| Desktop controller | HID, normally selector `0x15` | Desktop `0x9E` parser |
| TUF | Separate HID path and WMI/ACPI | Static classification and separate commands |
| Per-key | Separate HID builder | Status `keyboard_type = 3` |
| Wireless companion | Separate HID endpoints | Static product classification |
| Bump | Separate HID endpoint | Status region bit and separate path |
| Matrix/Slash | Reports `0x5E`/`0x5F` and separate commands | Role-specific probes |

The modern notebook branch using report ID `0x5D` is described in full below.
Matching command bytes in different branches do not make their packet formats
compatible.

Controller data is separated into:

```text
AuraEndpoint
    hid_path
    physical_parent
    vendor_id
    product_id
    usage_page
    usage
    report_id
    feature_report_length
    input_report_length?
    output_report_length?

AuraStatus
    keyboard_type
    firmware_generation
    layout_id
    physical_regions
    controller_features
    product_family?
    raw

AuraRunmodeView
    selector
    current_effect?
    intensity?
    effect_mask?
    classic_power_masks?
    extended_power_masks?
    raw
```

### 2. Discovering a Modern Notebook Controller

#### 2.1. Descriptor-driven discovery

```text
for each present HID collection:
    require Vendor ID == 0x0B05
    parse the HID report descriptor per report ID

    if Feature report 0x5D is absent:
        continue

    feature_len = exact Feature length for report ID 0x5D
    input_len   = exact Input length for report ID 0x5D, if present
    output_len  = exact Output length for report ID 0x5D, if present

    require feature_len >= 16

    perform handshake
    read and validate status 0x05

    if status is valid:
        retain endpoint as Aura controller

    attempt runmode 0x9E

    if runmode contains a valid effect mask:
        use firmware effect list
    else:
        use static fallback for this retained endpoint
```

Report length includes the report ID. It is calculated separately for each report
ID:

```text
total_length =
    1 + ceil((ReportSize * ReportCount) / 8)
```

The maximum HID collection length does not replace the length for a specific report ID.

If multiple interfaces under one physical USB parent pass `0x05`, they remain
candidates for the same device. Writes are allowed only to an endpoint whose role
has been confirmed by its descriptor, topology, a separate probe, or a hardware
trace. Ambiguous candidates remain available only for read-only
probe.

#### 2.2. HID collection match Armoury

Static Armoury match:

```text
VendorID == 0x0B05
UsagePage == 0xFF31 or UsagePage == 0xFF30
Usage == expected_usage
ProductID == expected_pid
```

Fallback table:

| PID | Usage | Selection tag | Report ID |
| ---: | ---: | ---: | ---: |
| `0x1866` | `0x80` | `0x12000` | `0x5E` |
| `0x19B6` | `0x80` | `0x12000` | `0x5E` |
| `0x1866` | `0x79` | `0x81001` | `0x5D` |
| `0x19B6` | `0x79` | `0x81001` | `0x5D` |
| `0x1869` | `0x79` | `0x81001` | `0x5D` |
| `0x1866` | `0x79` | `0x81000` | `0x5D` |
| `0x19B6` | `0x79` | `0x81000` | `0x5D` |
| `0x18C6` | `0x80` | `0x81000` | `0x5E` |
| `0x18BC` | `0x79` | `0x81000` | `0x5D` |
| `0x193B` | `0x80` | `0x13000` | `0x5E` |
| `0x19C8` | `0x80` | `0x14000` | `0x5E` |
| `0x18C6` | `0x79` | `0x81001` | `0x5D` |
| `0x1A30` | `0x79` | `0x81001` | `0x5D` |
| `0x19B6` | `0x82` | `0x81001` | `0x5F` |

For model prefix `GX703`, the `PID 0x18C6` entry that originally uses
`Usage 0x80` and report ID `0x5E` is replaced with:

```text
Usage     = 0x79
Report ID = 0x5D
```

The selection tag is not sent to firmware:

| Selection tag | Role |
| ---: | --- |
| `0x81001` | Main notebook for `keyboard_type` `0`, `1`, `2`, or `4` |
| `0x81000` | Per-key when `keyboard_type = 3`; also special PID `0x18BC` |
| `0x12000` | Desktop when `keyboard_type` is `208..210` |
| `0x13000` | Matrix/Slash candidate |
| `0x14000` | MIDI Box candidate |

#### 2.3. Descriptor fixture

Verified descriptor for report ID `0x5D`:

```text
06 31 FF 09 79 A1 01 85 5D
09 79 15 00 26 FF 00 75 08 95 1F 81 00
09 79 15 00 26 FF 00 75 08 95 3F 91 00
09 79 15 00 26 FF 00 75 08 95 3F B1 00 C0
```

Sizes:

| Report type | Data bytes | Total length including report ID |
| --- | ---: | ---: |
| Input | `31` | `32` |
| Output | `63` | `64` |
| Feature | `63` | `64` |

### 3. Handshake

Before the status request, this Feature report is sent:

```text
5D 41 53 55 53 20 54 65 63 68 2E 49 6E 63 2E 00 ...
   A  S  U  S     T  e  c  h  .  I  n  c  .
```

The buffer is zero-padded to `feature_report_length`.

Sequence:

```text
SET_FEATURE(pad([0x5D, "ASUS Tech.Inc.", 0x00], feature_len))
GET_FEATURE(pad([0x5D], feature_len))
```

The returned string is not a model name. It confirms the service handshake
used by the protocol.

### 4. Status `0x05`

#### 4.1. Request

```text
5D 05 20 31 00 20 00 00 ...
```

Sequence:

```text
SET_FEATURE(pad(request, feature_len))
GET_FEATURE(pad([0x5D], feature_len))
```

The response must begin with:

```text
5D 05 20 31 00
```

#### 4.2. Response Fields

| Offset | Field |
| ---: | --- |
| `0` | Report ID `0x5D` |
| `1..4` | Echo `05 20 31 00` |
| `5` | Exclusive end offset of the populated region |
| `6..8` | Unresolved |
| `9` | Keyboard/controller type |
| `10` | Firmware format generation |
| `11` | Unresolved |
| `12` | Layout ID |
| `13` | Physical-region mask |
| `14` | Controller-feature mask |
| `15..16` | Unresolved |
| `17` | Product family for generation `>= 0x23` |
| `18..payload_end-1` | Unresolved |

Safe parser:

```text
require response.length >= 15
require response[0..4] == [0x5D, 0x05, 0x20, 0x31, 0x00]

payload_end = response[5]
require 15 <= payload_end <= response.length

status.keyboard_type = response[9]
status.generation = response[10]
status.layout_id = response[12]
status.physical_regions = response[13]
status.controller_features = response[14]

if status.generation >= 0x23:
    require response.length >= 18
    require payload_end >= 18
    status.product_family = response[17]
```

A valid `0x05` response confirms an Aura controller. An error or missing `0x9E`
response does not invalidate this result.

#### 4.3. Keyboard/controller type

| Byte `9` | Class | Normalized Armoury type |
| ---: | --- | ---: |
| `0` | Legacy; zone write only with OneZoneRedEffect | `0` |
| `1` | Main notebook, topology not subdivided | `1` |
| `2` | Four-zone | `4` |
| `3` | Per-key | `11` |
| `4` | One-zone | `3` |
| `208` | Desktop class | `31` |
| `209` | Desktop class | `31` |
| `210` | Desktop class | `31` |
| Other | Unknown | `255` |

#### 4.4. Layout ID

| Byte `12` | Layout |
| ---: | --- |
| `1` | US |
| `2` | UK |
| `3` | JP |
| Other | US fallback |

#### 4.5. Physical regions

| Byte `13` bit | Region |
| ---: | --- |
| `0x01` | Logo |
| `0x02` | Lightbar |
| `0x10` | V-cut |
| `0x20` | Aero |
| `0x40` | Bump |
| `0x80` | Rear glow |

#### 4.6. Controller features

| Byte `14` bit | Meaning |
| ---: | --- |
| `0x04` | Firmware provides a default color |
| `0x08` | RGB wheel is available |
| `0x10` | One-zone red-effect capability |
| `0x40` | Key-position packet format is used |

`0x40` is not an indicator of per-key RGB: this bit also occurs on one-zone
controller.

#### 4.7. Product family

| Byte `17` | Family | Normalized type |
| ---: | --- | ---: |
| `0x01` | Strix | `15` |
| `0x02` | Flow | `24` |
| `0x04` | Zephyrus | `22` |
| `0x08` | TUF | `21` |
| `0x10` | NR2301 | `23` |
| `0x20` | Desktop | `31` |
| Other | Unknown | `255` |

#### 4.8. Verified Status Fixture

```text
5D 05 20 31 00 1A 01 40 00 04 23 04 01 00 46 03 11 02
```

Known fields:

```text
keyboard_type       = 0x04
generation          = 0x23
layout_id           = 0x01
physical_regions    = 0x00
controller_features = 0x46
product_family      = 0x02
```

`payload_end = 0x1A`, but the fixture contains only bytes `0..17`. Bytes `18..25`
of this response were not recovered.

### 5. Runmode `0x9E`

#### 5.1. Selectors

Primary notebook request:

```text
5D 9E 01 20 00 00 ...
```

Alternate selector:

```text
5D 9E 01 15 00 00 ...
```

Desktop generation `>= 0x22` uses selector `0x15` and a separate mask
table.

#### 5.2. Validation

```text
function read_runmode(selector):
    request = pad(
        [0x5D, 0x9E, 0x01, selector],
        feature_report_length
    )

    require SET_FEATURE(request) succeeds

    response_request = pad(
        [0x5D, 0x9E, 0x01, selector],
        feature_report_length
    )

    response = GET_FEATURE(response_request)

    require response.length >= 5
    require response[0..3] == [0x5D, 0x9E, 0x01, selector]
    require response[4] == 1

    return response
```

Minimum length:

| Required data | Last offset | Minimum |
| --- | ---: | ---: |
| Success marker | `4` | `5 bytes` |
| Current effect without intensity | `15` | `16 bytes` |
| Current effect with intensity | `19` | `20 bytes` |
| Effect mask | `21` | `22 bytes` |
| Classic power masks | `25` | `26 bytes` |
| Extended AC/DC masks | `29` | `30 bytes` |

A short valid response is used only for fields
that are actually present.

#### 5.3. Fields

| Offset | Field |
| ---: | --- |
| `0` | Report ID |
| `1..3` | `9E 01 <selector>` |
| `4` | Success marker `1` |
| `5` | Unresolved |
| `6` | Current firmware mode |
| `7..9` | Color 1: R, G, B |
| `10` | Speed |
| `11` | Raw direction |
| `12` | Unresolved |
| `13..15` | Color 2: R, G, B |
| `16..18` | Unresolved |
| `19` | Intensity |
| `20..21` | Effect mask |
| `22..25` | Classic power masks |
| `26..29` | Extended AC/DC masks |

Progressive parser:

```text
function parse_runmode(response, selector):
    view.selector = selector
    view.raw = response

    if response.length >= 16:
        view.current_effect = response[6..16]

    if response.length >= 20:
        view.intensity = response[19]

    if response.length >= 22:
        view.effect_mask = response[20..22]

    if response.length >= 26:
        view.classic_power_masks = response[22..26]

    if response.length >= 30:
        view.extended_power_masks = response[26..30]

    return view
```

#### 5.4. Selector policy

Armoury-compatible policy:

```text
primary = try selector 0x20

if primary is invalid and generation == 0x22:
    alternate = try selector 0x15
```

Capability-first policy:

```text
primary = try selector 0x20

if generation == 0x22
   and (primary is invalid or primary.length < 22):
    alternate = try selector 0x15
```

Views are not merged byte by byte.

```text
if alternate has effect_mask:
    authoritative_effect_mask = alternate.effect_mask
else if primary has effect_mask:
    authoritative_effect_mask = primary.effect_mask
else:
    use static fallback

if primary is valid:
    current_state = primary
else if alternate is valid:
    current_state = alternate
```

The alternate mask may be authoritative without becoming the source of the current
effect or power state.

### 6. Effect mask

#### 6.1. Notebook

| Firmware mask | Effect | Armoury ID | Firmware mode | `AuraModeNum` |
| --- | --- | ---: | ---: | --- |
| `byte20 & 0x01` | Static | `0` | `0` | `Static = 0` |
| `byte20 & 0x02` | Breathe | `1` | `1` | `Breathe = 1` |
| `byte20 & 0x04` | Color Cycle | `3` | `2` | `RainbowCycle = 2` |
| `byte20 & 0x08` | Rainbow | `4` | `3` | `RainbowWave = 3` |
| `byte20 & 0x10` | Star | `9` | `4` | `Star = 4` |
| `byte20 & 0x20` | Rain | `10` | `5` | `Rain = 5` |
| `byte20 & 0x40` | Reactive | `11` | `6` | `Highlight = 6` |
| `byte20 & 0x80` | Laser | `12` | `7` | `Laser = 7` |
| `byte21 & 0x01` | Ripple | `13` | `8` | `Ripple = 8` |
| `byte21 & 0x02` | Strobing | `2` | `10` | `Pulse = 10` |
| `byte21 & 0x08` | Comet | `5` | `11` | `Comet = 11` |
| `byte21 & 0x10` | Flash & Dash | `6` | `12` | `Flash = 12` |

The notebook parser does not use `byte21 & 0x04`.

Parsing:

```text
function parse_notebook_effect_mask(byte20, byte21):
    effects = []

    for row in notebook_effect_table:
        if row.source_byte & row.mask:
            effects.append({
                armoury_id,
                firmware_mode,
                aura_mode_num
            })

    return effects
```

Verified mask:

```text
byte20 = 0x07
byte21 = 0x02
```

Result:

```text
Static
Breathe
Color Cycle
Strobing

AuraModeNum = [0, 1, 2, 10]
```

#### 6.2. Desktop

Desktop selector `0x15` uses a different second mask byte:

| Firmware mask | Effect | Armoury ID | Firmware mode |
| --- | --- | ---: | ---: |
| `byte20 & 0x01` | Static | `0` | `0` |
| `byte20 & 0x02` | Breathe | `1` | `1` |
| `byte20 & 0x04` | Color Cycle | `3` | `2` |
| `byte20 & 0x08` | Rainbow | `4` | `3` |
| `byte20 & 0x10` | Star | `9` | `4` |
| `byte20 & 0x20` | Rain | `10` | `5` |
| `byte20 & 0x40` | Reactive | `11` | `6` |
| `byte20 & 0x80` | Laser | `12` | `7` |
| `byte21 & 0x01` | Ripple | `13` | `8` |
| `byte21 & 0x02` | Strobing | `2` | `10` |
| `byte21 & 0x04` | Comet | `5` | `11` |
| `byte21 & 0x08` | Flash & Dash | `6` | `12` |
| `byte21 & 0x20` | Blade | `14` | `14` |
| `byte21 & 0x40` | Irradiation | `17` | `17` |

Notebook and desktop mask tables are selected by controller class; they are not
combined.

The desktop parser reads the current effect and mask only through byte `21`.
Classic and extended power-state bytes `22..29` are not parsed by this branch.

#### 6.3. Mode conversion

| Armoury ID | Effect | Firmware mode |
| ---: | --- | ---: |
| `0` | Static | `0` |
| `1` | Breathe | `1` |
| `2` | Strobing | `10` |
| `3` | Color Cycle | `2` |
| `4` | Rainbow | `3` |
| `5` | Comet | `11` |
| `6` | Flash & Dash | `12` |
| `9` | Star | `4` |
| `10` | Rain | `5` |
| `11` | Reactive | `6` |
| `12` | Laser | `7` |
| `13` | Ripple | `8` |
| `14` | Blade | `14` |
| `16` | Flowtech | `13` |
| `17` | Irradiation | `17` |

The reverse conversion is the exact inverse of the table rows.

Flowtech has a converter case, but no capability bit for it was found in the
examined notebook/desktop mask parsers.

### 7. Current effect

| Offset | Field |
| ---: | --- |
| `6` | Firmware mode |
| `7..9` | Color 1 R/G/B |
| `10` | Speed |
| `11` | Raw direction |
| `13..15` | Color 2 R/G/B |
| `19` | Intensity |

Speed:

| Firmware byte | Level |
| ---: | --- |
| `0xF5` | Fast / `1` |
| `0xEB` | Medium / `2` |
| `0xE1` | Slow / `3` |

Direction:

| Raw byte | Direction | Armoury internal |
| ---: | --- | ---: |
| `0` | Right | `1` |
| `1` | Left | `2` |
| `2` | Up | `3` |
| `3` | Down | `4` |

Intensity:

| Firmware byte | Level |
| ---: | ---: |
| `0x00` | `0` |
| `0x55` | `1` |
| `0xAA` | `2` |
| `0xFF` | `3` |

### 8. Writing a Notebook Zone Effect

#### 8.1. Dispatch

| Branch | Condition |
| --- | --- |
| Per-key | `keyboard_type == 3` |
| Zone | `keyboard_type == 4`, `keyboard_type == 2`, or (`keyboard_type == 0` and `controller_features & 0x10`) |
| Desktop | `keyboard_type in [208, 209, 210]` or product family `0x20` |
| TUF | TUF product family or a separate static classification |
| Wireless companion | Separate static classification |
| Bump | Separate Bump endpoint has been discovered |

The contract below applies only to Zone.

`keyboard_type = 1` confirms a main notebook endpoint, but does not by itself
select the Zone, Per-key, or Desktop write branch. Without additional
classification, such a controller remains read-only.

#### 8.2. `B3` layout

The logical command is `16 bytes` long:

| Offset | Field |
| ---: | --- |
| `0` | Report ID `0x5D` |
| `1` | Command `0xB3` |
| `2` | Zone; `0` for the entire one-zone keyboard |
| `3` | Firmware mode |
| `4..6` | Color 1 R/G/B |
| `7` | Speed |
| `8` | Direction |
| `9` | Breathe second-color marker |
| `10..12` | Color 2 R/G/B |
| `13..15` | Zeros |

Typed builder:

```text
function build_zone_effect(mode, effect, keyboard_type, one_zone_red):
    packet = zeroes(16)

    packet[0] = 0x5D
    packet[1] = 0xB3
    packet[2] = effect.zone
    packet[3] = mode
    packet[8] = encode_direction(effect.direction)

    if mode not in [2, 3]:
        packet[4] = effect.color1.r
        packet[5] = effect.color1.g
        packet[6] = effect.color1.b

    if mode in [1, 2, 3]:
        packet[7] = encode_speed(effect.speed)

    if mode == 1:
        if keyboard_type == 0 and one_zone_red:
            packet[9] = 0
        else:
            packet[9] = 1
            packet[10] = effect.color2.r
            packet[11] = effect.color2.g
            packet[12] = effect.color2.b

    return packet
```

Encoding:

```text
Fast   -> 0xF5
Medium -> 0xEB
Slow   -> 0xE1

Right -> 0
Left  -> 1
Up    -> 2
Down  -> 3
```

Color 1 is zeroed for Color Cycle and Rainbow. `IsRandomColor` is not serialized
in this packet. Byte `9` applies only to the second Breathe color.

Example: Color Cycle, Medium, Right:

```text
5D B3 00 02 00 00 00 EB 00 00 00 00 00 00 00 00
```

#### 8.3. Normal and Custom Mode IDs

Normal path:

```text
ArmouryEffectId
    -> armoury_to_firmware_mode()
    -> FirmwareMode
    -> build_zone_effect()
```

The custom four-zone path uses a local `fourIndex`:

```text
custom_mode = 10 if fourIndex == 4 else fourIndex
```

`FourIndex`, `ArmouryEffectId`, and `FirmwareMode` are distinct types.

In the examined Armoury version, the common builder unconditionally performs:

```text
if input_mode == 4:
    input_mode = 10
```

For custom `fourIndex = 4`, this is the expected local remap. For normal Star, it produces:

```text
Armoury ID 9 -> firmware mode 4 -> written mode 10
```

Readback interprets mode `4` as Star and mode `10` as Strobing.
Therefore, the `4 -> 10` remap does not apply to a typed normal `FirmwareMode`;
it remains only in the custom `FourIndex` conversion.

#### 8.4. Multi-zone packets

The four-zone path sends these zones:

```text
1, 2, 3, 4
```

Additional zones:

| Internal model type | Additional zone IDs |
| ---: | --- |
| `5` | `5`, `8`, `9` |
| `6` | `5`, `6`, `7` |
| Other | None |

RGB offsets in the input custom record:

| Zone | R/G/B offsets |
| ---: | --- |
| `1` | `0 / 4 / 8` |
| `2` | `12 / 16 / 20` |
| `3` | `24 / 28 / 32` |
| `4` | `36 / 40 / 44` |
| `5` | `48 / 52 / 56` |
| `6` | `60 / 64 / 68` |
| `7` | `72 / 76 / 80` |
| `8` | `84 / 88 / 92` |
| `9` | `96 / 100 / 104` |

One `B3` is built for each zone. Mode, speed, and direction are identical;
bytes `4..6` come from the RGB offsets for the corresponding zone.

This builder does not define the physical names of zones `5..9`.

### 9. Sending and Finalizing an Effect

#### 9.1. HID Transport Selection

Each logical `B3`, `B4`, or `B5` command is `16 bytes` long.

```text
function send_aura_command(command16, descriptor):
    if report ID 0x5D has Output item:
        report_len = output_report_length(0x5D)
        require report_len >= 16
        report = pad(command16, report_len)
        return write_output(report)

    if report ID 0x5D has Feature item:
        report_len = feature_report_length(0x5D)
        require report_len >= 16
        report = pad(command16, report_len)
        return set_feature(report)

    return UnsupportedTransport
```

Feature and Output lengths are not interchangeable. There is no automatic
fallback from Output to Feature after a write error.

#### 9.2. `B4` and `B5`

```text
5D B4 00 00 00 00 00 00 00 00 00 00 00 00 00 00
5D B5 00 00 00 00 00 00 00 00 00 00 00 00 00 00
```

Order used by the examined Armoury notebook-zone branch:

```text
B3 -> B4 -> B5
```

For multiple zones:

```text
B3(zone 1)
B3(zone 2)
B3(zone 3)
B3(zone 4)
[additional B3 zones]
B4
B5
```

Other implementations use `B3 -> B5 -> B4`. The individual roles of `B4` and
`B5` have not been established; the order is selected as a controller-family
quirk, not as a global Aura constant.

Armoury inserts no delay between `B3`, `B4`, and `B5`, and does not retry a
command after an error.

#### 9.3. Write Result

In the examined branch:

```text
protocol acknowledgement = absent
automatic 0x9E readback  = absent
```

A successful HID system call confirms only that the report was transferred.

Armoury takes a shared HID lock inside each individual transport call:

```text
lock -> send B3 -> unlock
lock -> send B4 -> unlock
lock -> send B5 -> unlock
```

Between commands, another caller may insert a report for the same controller.
An independent implementation should serialize the entire effect sequence under
one outer lock; the inner transport helper must not reacquire a
non-recursive mutex.

An immediate `0x9E` may be used as diagnostic readback, but its reliability as an
acknowledgement after `B3/B4/B5` has not been confirmed.

If the sequence stops after any report, the hardware state is considered unknown;
the examined branch has no rollback command.

#### 9.4. Per-key custom EC: `0xB8`

The branch is selected when:

```text
keyboard_type == 3
EC mode in {21, 22}
custom_page in 1..3
```

Initial report:

```text
[RID, B8, 05, 00, 00, 00, 00, ...]
```

It is followed by nine effect records. The firmware indices appear in this exact
order:

```text
01, 0A, 02, 03, 04, 05, 06, 07, 08
```

An effect record occupies `16 bytes`:

| Offset | Value |
| ---: | --- |
| `0` | Report ID keyboard endpoint |
| `1` | `0xB8` |
| `2` | `0x04` |
| `3` | Firmware effect index |
| `4..6` | RGB1 |
| `7` | Speed `1/2/3 -> F5/EB/E1` |
| `8` | `direction - 1` only for effect `3`, otherwise `0` |
| `9` | `FF` for random; replaced with `01` for effect `1` |
| `10..12` | RGB2 only for effect `1` |
| `13..15` | `00` |

After the effect records, the following delay is observed:

```text
200 ms
```

The matrix contains `21` columns and `8` rows. Each cell has:

```text
Cell
    effect_selector
    r
    g
    b
    timing_enabled
    timing_value
```

The effect-selector table uses subcommand `0x03`. One report contains up to
six columns:

```text
pages:
    page 0 -> columns 0..5
    page 1 -> columns 6..11
    page 2 -> columns 12..17
    page 3 -> columns 18..20
```

```text
report[0..3] = [RID, B8, 03, page]

for each column on page:
    for row in 0..7:
        raw = cell[column][row].effect_selector

        encoded =
            FE        if raw == 0
            0A        if raw == 3
            raw - 1   if raw in {1, 2}
            raw - 2   if raw in 4..10
            raw - 1   if raw > 10

        append encoded
```

The RGB table uses subcommand `0x01`. One report contains two columns,
each with eight RGB triplets:

```text
page 0  -> columns 0,1
page 1  -> columns 2,3
...
page 9  -> columns 18,19
page 10 -> column 20
```

```text
report[0..3] = [RID, B8, 01, page]
payload = RGB(cell[column][row])
```

The timing table uses subcommand `0x02` and the same `6 x 8` subdivision as
effect-selector:

```text
report[0..3] = [RID, B8, 02, page]

payload_byte =
    cell.timing_value
    if cell.timing_enabled != 0
    else 00
```

Table reports are built in a `64-byte` buffer. The endpoint must have a suitable
Output or Feature report at least `64` bytes long; the tail of the last page is
zero-filled.

The Armoury transport for this branch allocates the Feature length, copies a fixed
`64 bytes`, and passes the Output length to `WriteFile`. These three sizes must not
be mixed: the buffer is allocated and padded to the length of the transport actually
Output/Feature report.

If `LogoIndex != 0`, the following is sent:

```text
[RID, B8, 05, 01, ...]
```

Sparse presets:

| LogoIndex | Nonzero offsets |
| ---: | --- |
| `1` | `4=32`, `7=FF`, `10=FF`, `14=FF`, `15=FF` |
| `2` | `4=FF`, `9=FF`, `11=14`, `12=7E`, `13=FF` |
| `3` | `7=FF`, `13=C6`, `14=9B` |
| `4` | `6=FF`, `10=FF`, `11=30` |
| `5` | `5=FF`, `9=FF`, `11=FF`, `14=FF` |
| `6` | `4=94`, `5=FF`, `6=B9`, `7=FF`, `11=FF`, `15=FF` |

After the tables:

```text
B8... reports
[RID, B5, 01]
[RID, B4, 01]
[RID, B5, 01]
```

The first `B5 01` is sent inside the upload function; the caller adds
`B4 01/B5 01`. Acknowledgement and readback are absent.

#### 9.5. Desktop effect builder

Normal report:

```text
report = zeroes(16)
report[0..3] = [RID, B3, 00, firmware_mode]

if firmware_mode in {2, 3}:
    report[4..6] = 00 00 00
else:
    report[4..6] = RGB1

if firmware_mode in {1, 2, 3}:
    report[7] = speed_to_firmware

report[8] = direction - 1

if random:
    report[9] = FF

if firmware_mode == 1:
    report[9] = 01
    report[10..12] = RGB2
```

For Breathe, marker `01` replaces random marker `FF`.

The desktop custom record is `60 bytes` long. Zones `1..4` are sent:

| Zone | RGB offsets |
| ---: | --- |
| `1` | `0`, `4`, `8` |
| `2` | `16`, `20`, `24` |
| `3` | `28`, `32`, `36` |
| `4` | `40`, `44`, `48` |

Common offsets:

```text
speed     = 52
direction = 56
```

Each zone has its own local effect index. Index `4` is converted to firmware
mode `10`; the others are written without remapping. Speed is encoded only
for local modes `1`, `2`, and `3`. Byte `8` is always `direction - 1`.

Sequences:

```text
EC mode 21/22:
    custom page 1
    [RID, B4, 01]
    [RID, B5, 01]

normal EC mode:
    normal page 3
    [RID, B4, 00]
    [RID, B5, 00]
```

Post-write readback is absent.

#### 9.6. GZ700 Wireless and Mainboard Mirror

| USB PID | Role |
| ---: | --- |
| `0x18BC` | Wireless path |
| `0x18C6` | Mainboard path |

Dispatch:

| Report ID | Path |
| ---: | --- |
| `0x5A` | Wireless |
| `0x5E` | Mainboard |

Wireless transport:

```text
allocate descriptor Feature length
copy 16 logical bytes
wait 30 ms
HidD_SetFeature
wait 50 ms
```

The mainboard transport selects `WriteFile` if the descriptor declares an Output
report; otherwise it uses `HidD_SetFeature`. Each variant uses the length of its
corresponding report.

In the examined Armoury mainboard branch, `WriteFile` incorrectly receives the
Feature length. This is not part of the wire contract; Output transport passes
Output report length.

The per-key builder on the wireless path changes only byte `0` to the wireless
RID. The remaining `B3/B8` bytes are preserved.

The mainboard mirror uses a separate mode table:

| Armoury ID | Mainboard firmware mode |
| ---: | ---: |
| `0`, `1`, `2`, `3` | `0` |
| `4` | `3` |
| `5` | `11` |
| `6` | `12` |
| `9` | `4` |
| `10` | `5` |
| `11`, `12`, `13` | `0` |
| `14` | `14` |
| `16` | `13` |
| other | Original value |

Mainboard packet:

```text
[RID, B3, 00, mode, RGB1, speed, direction, marker, RGB2, 00, 00, 00]
```

Additional rules:

```text
Armoury ID 3:
    RGB1.r = FF

Armoury ID in {11,12,13} and random:
    RGB1 = FF 00 00

direction:
    internal 1 or 3 -> 0
    internal 2 or 4 -> 1
```

After the effect report:

```text
[RID, B4]
[RID, B5]
```

This mode table applies only to the GZ700 mainboard mirror.

#### 9.7. Bump effect

The Bump endpoint is identified by this Feature response:

```text
response[9]  == 0x41
response[10] == 0x38
```

An effect is sent only for these firmware modes:

```text
0, 1, 2, 3, 10
```

Packet:

| Offset | Value |
| ---: | --- |
| `0` | Bump report ID |
| `1` | `B3` |
| `2` | `00` |
| `3` | Firmware mode |
| `4..6` | RGB1 |
| `7` | Speed `F5/EB/E1` for internal `1/2/3`, otherwise `00` |
| `8` | `direction - 1` |
| `9` | `00` |
| `10..12` | RGB2 |
| `13..15` | `00` |

Bump does not zero RGB1 for modes `2/3` and does not set Breathe marker `01`.

Sequence:

```text
[bump_RID, B3, ...]
[bump_RID, B4]
[bump_RID, B5]
```

The mainboard transport is used. Acknowledgement and automatic readback
are absent.

### 10. Power-state masks

#### 10.1. Classic readback

Runmode bytes `22..25`:

| Byte | Bit | Phase | Region |
| ---: | ---: | --- | --- |
| `22` | `0x01` | Boot | Logo |
| `22` | `0x02` | Boot | Keyboard |
| `22` | `0x04` | Awake | Logo |
| `22` | `0x08` | Awake | Keyboard |
| `22` | `0x10` | Sleep | Logo |
| `22` | `0x20` | Sleep | Keyboard |
| `22` | `0x40` | Shutdown | Logo |
| `22` | `0x80` | Shutdown | Keyboard |
| `23` | `0x01` | Awake | Aero |
| `23` | `0x02` | Boot | Lightbar |
| `23` | `0x04` | Awake | Lightbar |
| `23` | `0x08` | Sleep | Lightbar |
| `23` | `0x10` | Shutdown | Lightbar |
| `24` | `0x01` | Boot | V-cut |
| `24` | `0x02` | Awake | V-cut |
| `24` | `0x04` | Sleep | V-cut |
| `24` | `0x08` | Shutdown | V-cut |
| `24` | `0x10` | Boot | Bump |
| `24` | `0x20` | Awake | Bump |
| `24` | `0x40` | Sleep | Bump |
| `24` | `0x80` | Shutdown | Bump |
| `25` | `0x01` | Boot | Rear glow |
| `25` | `0x02` | Awake | Rear glow |
| `25` | `0x04` | Sleep | Rear glow |
| `25` | `0x08` | Shutdown | Rear glow |

Each bit is decoded independently. A region-specific bit is exposed only if the
corresponding physical region is declared by status byte `13`; keyboard bits
are read independently.

#### 10.2. Classic encoder

For each phase:

```text
region_bit =
    phase_enabled
    and (
        region_checkbox_is_supported
            ? region_enabled
            : true
    )
```

Awake uses the current AC or DC profile. The aggregate `light_zone` field is
copied to Logo, Lightbar, and Aero in the selected profile.

The encoder uses the same layout as readback bytes `22..25`:

```text
mask = encode_classic_power_state(selected_profile)

byte0 = mask & 0xFF
byte1 = (mask >> 8) & 0xFF
byte2 = (mask >> 16) & 0xFF
byte3 = (mask >> 24) & 0xFF
```

#### 10.3. Classic write

Logical command:

```text
5D BD 01 <byte0> <byte1> <byte2> <byte3>
```

The remainder of the selected HID report is zero-filled.

The transport is selected according to the available Output/Feature report
`0x5D` and uses the length of the selected report.

No separate `B4`/`B5` is sent after `0xBD`. Protocol acknowledgement and
automatic readback are absent.

#### 10.4. Extended AC/DC readback

The extended format is present when:

```text
response[26] & 0x01
```

| Byte | Bit | Profile | Region |
| ---: | ---: | --- | --- |
| `26` | `0x01` | Marker | Extended format present |
| `26` | `0x02` | AC | Keyboard |
| `26` | `0x04` | AC | Logo |
| `26` | `0x08` | AC | Lightbar |
| `26` | `0x10` | AC | Aero |
| `26` | `0x40` | AC | V-cut |
| `26` | `0x80` | AC | Rear glow |
| `27` | `0x01` | AC | Wheel |
| `27` | `0x02` | AC | Bump |
| `28` | `0x02` | DC | Keyboard |
| `28` | `0x04` | DC | Logo |
| `28` | `0x08` | DC | Lightbar |
| `28` | `0x10` | DC | Aero |
| `28` | `0x40` | DC | V-cut |
| `28` | `0x80` | DC | Rear glow |
| `29` | `0x01` | DC | Wheel |
| `29` | `0x02` | DC | Bump |

Bits `0x20` in bytes `26`/`28` and bits above `0x02` in bytes `27`/`29` are not
interpreted.

No separate write command for bytes `26..29` was found. Armoury stores two
profiles, selects AC or DC, encodes it in classic `0xBD`, and repeats the write
when the power source changes.

```text
if AC profile != DC profile:
    reapply_on_power_source_change = true
```

### 11. Alternate Power Branches

#### 11.1. TUF WMI

Keyboard-only mask:

| Phase | Pair bits |
| --- | ---: |
| Boot | `0x01 \| 0x02` |
| Awake | `0x04 \| 0x08` |
| Sleep | `0x10 \| 0x20` |
| Shutdown | `0x40 \| 0x80` |

Both bits in a pair are set together when the phase and keyboard are enabled.

```text
for selector in [0, 1]:
    value =
        ((mask8 & 0xFF) << 16)
        | (selector << 8)
        | 0xBD

    DEVS(0x00100057, value)
```

#### 11.2. Indicator switch

```text
DEVS(
    0x000600C2,
    enabled ? 0x00000007 : 0x00000000
)
```

#### 11.3. Desktop overclocking light

```text
[report_id, 0xBE, 0x01,
 enabled ? 0x20 : 0x00,
 0x00, 0x00, 0x00]
```

#### 11.4. Wireless companion

The first endpoint receives the low `16 bits` of the classic mask:

```text
[wireless_report_id_A, 0xBD, 0x01,
 classic.byte0, classic.byte1,
 0x00, 0x00, 0x00, 0x00]
```

Second endpoint:

```text
secondary = 0

if boot_enabled and boot_logo:
    secondary |= 0x002

if awake_enabled and awake_logo:
    secondary |= 0x008

if sleep_enabled and sleep_logo:
    secondary |= 0x020

if shutdown_enabled and shutdown_logo:
    secondary |= 0x080

if awake_wheel:
    secondary |= 0x100
```

```text
[wireless_report_id_B, 0xBD, 0x01,
 secondary.byte0, secondary.byte1,
 0x00, 0x00, 0x00, 0x00]
```

The roles of endpoints A/B cannot be established from the packet builder alone.

Observed dispatch:

| Report ID | Transport branch |
| ---: | --- |
| `0x5A` | Wireless helper |
| `0x5E` | Separate mainboard helper |

#### 11.5. Bump

```text
[bump_report_id, 0xBD, 0x01,
 mask.byte0, mask.byte1, mask.byte2,
 0x00, 0x00, 0xFF, 0x00, 0x00, 0x00, 0x00]
```

The following bit is cleared in the copy of the mask:

```text
if (!awake_enabled or !awake_bump)
   and !bump_region_present:
    mask &= ~0x00000400
```

### 12. Keyboard brightness

Runmode byte `19`:

| Level | Firmware byte |
| ---: | ---: |
| `0` | `0x00` |
| `1` | `0x55` |
| `2` | `0xAA` |
| `3` | `0xFF` |

The standard notebook path in Armoury passes level `0..3` to Windows HCONTROL:

```text
wParam = 0xC7
lParam = level + 128
timeout = 15000 ms
```

The next raw firmware setter in this path was not recovered. On Linux, a
standard notebook uses the kernel LED class `asus::kbd_backlight` when
it is present.

Desktop and the separate wireless path use:

```text
[report_id, 0xBA, 0xC5, 0xC4, level, 0x00, 0x00]
```

This packet must not be applied to a standard notebook endpoint without a
separate probe. Acknowledgement and automatic readback are absent.

### 13. Firmware defaults

#### 13.1. N-key default request

The primary N-key endpoint is used, or the separate Bump endpoint if it has
been discovered.

```text
[report_id, 0x9B, 0x01, 0x01, 0x08, 0x00, ...]
```

Sequence:

```text
SET_FEATURE(pad(request, feature_len))
GET_FEATURE(pad(request_prefix, feature_len))
```

Minimum response length:

```text
13 bytes
```

Echo validation:

```text
response[0..4] ==
    [report_id, 0x9B, 0x01, 0x01, 0x08]
```

Fields:

| Offset | Field |
| ---: | --- |
| `5` | Default firmware mode |
| `6..8` | Default R/G/B |
| `9` | Unresolved internal value |
| `10..12` | Default power R/G/B |

```text
defaults.mode =
    firmware_to_armoury_mode(response[5])

defaults.color =
    RGB(response[6], response[7], response[8])

defaults.power_color =
    RGB(response[10], response[11], response[12])
```

Default color is exposed only if status byte `14` contains bit `0x04`.

#### 13.2. Slash-specific request

Slash uses a separate endpoint:

```text
[slash_report_id, 0xD2, 0x03, 0x00, 0x0C, 0x00, ...]
```

The function checks only:

```text
response[6] != 0
```

It does not parse effect bits and is not a source for the common notebook effect
list.

### 14. Static Effect Catalog

| Armoury ID | UI record | EC record | Effect |
| ---: | --- | --- | --- |
| `0` | `Effect1` | `ECEffect1` | Static |
| `1` | `Effect2` | `ECEffect2` | Breathe |
| `2` | `Effect3` | `ECEffect3` | Strobing |
| `3` | `Effect4` | `ECEffect4` | Color Cycle |
| `4` | `Effect5` | `ECEffect5` | Rainbow |
| `5` | `Effect6` | `ECEffect6` | Comet |
| `6` | `Effect7` | `ECEffect7` | Flash & Dash |
| `7` | `Effect8` | `ECEffect8` | Music |
| `8` | `Effect9` | `ECEffect9` | Temperature |
| `9` | `Effect10` | `ECEffect10` | Star |
| `10` | `Effect11` | `ECEffect11` | Rain |
| `11` | `Effect12` | `ECEffect12` | Reactive |
| `12` | `Effect13` | `ECEffect13` | Laser |
| `13` | `Effect14` | `ECEffect14` | Ripple |
| `14` | `Effect15` | `ECEffect15` | Blade |
| `15` | `Effect16` | — | Starry Night |
| `16` | `Effect17` | — | Flowtech |
| `17` | `Effect18` | — | Irradiation |
| `18` | `Effect19` | — | Screen Extension |
| `19` | `Effect20` | — | Audio Analyzer |

Common record fields:

```text
ColorR, ColorG, ColorB
Color2R, Color2G, Color2B
Direction
DirectType
Random
Ext1
Speed
SpeedType
```

The static catalog defines defaults and available UI parameters. Firmware effects
are selected from the `0x9E` mask; software-only effects are not added to the firmware
list.

Resolution:

```text
if firmware effect mask is valid:
    supported_firmware_effects =
        parse mask
else:
    supported_firmware_effects =
        model/static fallback

for each supported effect:
    attach defaults from the matching static record
```

Saved user mode:

```text
if saved mode is supported:
    keep saved mode and compatible parameters
else:
    select Static
```

The current firmware state is imported during initial setup or an explicit
synchronization request. A normal repeated capability probe does not overwrite
user settings.

### 15. Complete Algorithm

#### 15.1. Initialization

```text
function discover_aura():
    candidates = []

    for collection in enumerate_hid():
        if collection.vendor_id != 0x0B05:
            continue

        descriptor = parse_report_descriptor(collection)

        if descriptor has no Feature report 0x5D:
            continue

        endpoint = build_endpoint_from_descriptor(collection, report_id=0x5D)

        if endpoint.feature_report_length < 16:
            continue

        if handshake(endpoint) failed:
            continue

        status_raw = read_status_0x05(endpoint)

        if status_raw is invalid:
            continue

        endpoint.status = parse_status(status_raw)

        is_desktop =
            endpoint.status.keyboard_type in [208, 209, 210]
            or endpoint.status.product_family == 0x20

        if is_desktop
           and endpoint.status.generation >= 0x22:
            desktop =
                try_read_runmode(endpoint, selector=0x15)

            endpoint.runmode_desktop =
                parse_progressive(desktop) if valid

            endpoint.effect_mask =
                desktop.effect_mask if present

            endpoint.current_state =
                desktop if valid
        else:
            primary = try_read_runmode(endpoint, selector=0x20)
            alternate = None

            if endpoint.status.generation == 0x22
               and (primary is invalid or primary.length < 22):
                alternate =
                    try_read_runmode(endpoint, selector=0x15)

            endpoint.runmode_primary =
                parse_progressive(primary) if valid

            endpoint.runmode_alternate =
                parse_progressive(alternate) if valid

            if alternate contains effect mask:
                endpoint.effect_mask = alternate.effect_mask
                endpoint.effect_mask_source = 0x15
            else if primary contains effect mask:
                endpoint.effect_mask = primary.effect_mask
                endpoint.effect_mask_source = 0x20
            else:
                endpoint.effect_mask = None

            if primary is valid:
                endpoint.current_state = primary
            else if alternate is valid:
                endpoint.current_state = alternate

        candidates.append(endpoint)

    controllers =
        group candidates by physical USB parent

    for controller in controllers:
        resolve write endpoint by:
            unique valid 0x5D collection
            descriptor role
            topology
            role-specific probe
            confirmed quirk

        if controller.effect_mask exists:
            controller.effects =
                parse notebook or desktop mask
        else:
            controller.effects =
                static fallback

        attach static parameter defaults

        if saved mode not in controller.effects:
            saved mode = Static

    return controllers
```

#### 15.2. Applying an Effect

```text
function set_aura_effect(controller, requested):
    require controller.write_endpoint is resolved
    require requested.mode in controller.effects

    normalized =
        validate parameters against effect definition

    sequence =
        match controller.write_kind:
            NOTEBOOK_ZONE ->
                build notebook B3 zones
                + B4 00
                + B5 00

            PER_KEY_CUSTOM ->
                build B8 effect records and matrix pages
                + B5 01
                + B4 01
                + B5 01

            DESKTOP_NORMAL ->
                build desktop B3
                + B4 00
                + B5 00

            DESKTOP_CUSTOM ->
                build four desktop B3 zones
                + B4 01
                + B5 01

            GZ700_WIRELESS ->
                build selected B3/B8 sequence
                replace report ID with 0x5A
                + matching branch finalize

            GZ700_MAINBOARD ->
                build mainboard-mapped B3
                + B4
                + B5

            BUMP ->
                build bump B3
                + B4
                + B5

    lock controller

    for packet in sequence:
        require descriptor-selected transport succeeds

    unlock controller

    persist requested state as pending/unverified
    return TransportAccepted
```

`TransportAccepted` does not mean firmware acknowledgement.

#### 15.3. Power state

```text
function set_aura_power(controller, settings, power_source):
    selected =
        settings.ac if power_source == AC
        else settings.dc

    classic_mask =
        encode classic Boot/Awake/Sleep/Shutdown state

    if controller is TUF:
        send two DEVS(0x00100057, packed selector values)
    else:
        send [report_id, 0xBD, 0x01, mask bytes]

    if settings.ac != settings.dc:
        register reapply on power-source change
```

After resume:

```text
reopen HID endpoint
repeat status and capability discovery
resolve write endpoint again
apply saved mode only if still supported
reapply power mask for current AC/DC source
```

### 16. Branch Boundaries

| Branch | Implementable from this contract | Unresolved part |
| --- | --- | --- |
| Notebook discovery/status | Descriptor probe, handshake, `0x05`, all known offsets and masks | Status fields after offset `17` |
| Notebook effect discovery | Selectors `0x20`/`0x15`, validation, progressive parser, and mask mapping | Semantics of unknown fields |
| Notebook zone write | Typed `B3`, zones, descriptor padding, and Armoury sequence | Meaning of `B4`/`B5`, firmware acknowledgement |
| Notebook power | Classic/extended readback and classic `0xBD` write | Separate extended-mask write |
| Brightness | `0x9E` readback and desktop/wireless packet | Raw notebook setter after HCONTROL |
| Per-key | `B8` effect records, 21x8 page layouts, Logo presets, and finalize sequence | Firmware acknowledgement and semantics of sparse Logo bytes |
| Desktop | Selector `0x15`, mask, normal/custom `B3` builders, and finalize | Firmware acknowledgement |
| TUF | Basic effect encoder, general settings, and WDL from Module 17 | `low_argument` semantics and effect readback |
| GZ700 wireless/mainboard | PID/RID routing, transport, per-key forwarding, and mainboard converter | Firmware acknowledgement |
| Bump | Status signature, effect/power packets, and finalize | Independent capability query and acknowledgement |
| Matrix/Slash | C0/C3/C4/C5/C6/BC, D1/D2/D3/D4/D5/D7/D8, and UUID frames from Module 17 | Matrix rendered content and response-derived Slash pool |

---

## Module 4. Performance Profiles and P/E Cores

### 1. Value Domains

Armoury Crate uses two distinct layers:

| Layer | Values | Purpose |
| --- | --- | --- |
| Recipe | `0`, `1`, `2`, `3`, `4`, `9` | Complete user-facing profile |
| Firmware thermal policy | `0`, `1`, `2` | BIOS cooling-controller mode |

A recipe combines several independent operations:

```text
thermal policy
CPU tuning
GPU tuning
fan range or fan curve
Whisper
Windows power policy
```

A recipe index must not be passed to ASUS WMI as a thermal policy.

Complete recipe set:

| Index | Armoury name | Configuration name | Power source |
| ---: | --- | --- | --- |
| `0` | Windows | `Windows` | AC/DC |
| `1` | Silent | `Saves` | AC/DC |
| `2` | Performance | `Balance` | AC/DC |
| `3` | Turbo | `Turbo` | AC |
| `4` | Manual | `Manual` | AC |
| `9` | Manual | `DCManual` | DC |

Firmware thermal policy:

| Value | Mode |
| ---: | --- |
| `0` | Base policy used by Windows/Performance/DC Manual |
| `1` | Turbo policy, also the base for AC Manual |
| `2` | Silent policy |

Manual has no separate firmware value. AC Manual starts with policy `1`,
while DC Manual starts with policy `0`; tuning and fans are then applied
separately.

### 2. Thermal policy

#### 2.1. Discovery

The request uses scalar `DSTS` from Module 2:

```text
method    = DSTS
device_id = 0x00120075
```

Relevant field layout:

| Bits | Meaning |
| --- | --- |
| `0..3` | Capability nibble |
| `16` | Response is supported |
| remaining | Not interpreted by this path |

Response `0xFFFFFFFE` means the function is absent. Other standard
`DSTS` error values are likewise rejected according to Module 2.

Armoury Crate converts the capability nibble into the number of available modes:

```text
if valid(response):
    capability = response & 0x0F
    supported_mode_count =
        3 if (capability & 0x02) != 0
        else 2
else:
    supported_mode_count = 0
```

Only bit `0x02` is checked. The `supported_mode_count` value describes the
availability of profile-logic branches; it is neither the current recipe nor
the current thermal policy.

#### 2.2. Write

The write uses scalar `DEVS`:

```text
method    = DEVS
device_id = 0x00120075
value     = 0 | 1 | 2
```

The operation is accepted only when both conditions hold:

```text
DeviceIoControl/WMI transport succeeded
response_u32 == 1
```

A response of `0`, or any other value, is not considered confirmation.

#### 2.3. Recipe Conversion

| Recipe | Condition | Firmware policy |
| --- | --- | ---: |
| Windows `0` | always | `0` |
| Silent `1` | `supported_mode_count >= 3` | `2` |
| Silent `1` | otherwise | `0` |
| Performance `2` | `supported_mode_count > 0` | `0` |
| Turbo `3` | `supported_mode_count > 0` | `1` |
| AC Manual `4` | `supported_mode_count > 0` | `1` |
| DC Manual `9` | `supported_mode_count > 0` | `0` |

Windows sends policy `0` even when
`supported_mode_count == 0`. For Performance, Turbo, AC Manual, and DC Manual,
Armoury skips the write if the probe found no modes.

Normalized function:

```text
function thermal_policy_for_recipe(recipe, supported_mode_count):
    switch recipe:
        case WINDOWS:
            return 0

        case SILENT:
            return 2 if supported_mode_count >= 3 else 0

        case PERFORMANCE:
            return 0 if supported_mode_count > 0 else NONE

        case TURBO:
            return 1 if supported_mode_count > 0 else NONE

        case AC_MANUAL:
            return 1 if supported_mode_count > 0 else NONE

        case DC_MANUAL:
            return 0 if supported_mode_count > 0 else NONE

        default:
            return INVALID
```

Application:

```text
policy = thermal_policy_for_recipe(recipe, supported_mode_count)

if policy == INVALID:
    reject recipe

if policy != NONE:
    response = DEVS(0x00120075, policy)
    require response == 1

if recipe == AC_MANUAL or recipe == DC_MANUAL:
    apply manual fan configuration
```

A single successful write to `0x00120075` does not mean that the complete recipe
was applied. Results for CPU, GPU, thermal policy, and each fan must be stored
separately.

#### 2.4. Armoury Saved State

After response `1`, Armoury stores the last accepted raw policy as:

```text
HKLM\SOFTWARE\ASUS\ARMOURY CRATE Service\ThrottlePlugin\ROG ATKStatus
    ThermalPolicyIndex : DWORD
```

Recipe indices are stored separately:

```text
ThrottleModeOnAC : DWORD, default 2
ThrottleModeOnDC : DWORD, default 2
```

These values are not firmware readback. `ThermalPolicyIndex` contains the
raw policy `0..2`, while `ThrottleModeOnAC/DC` contains recipe `0,1,2,3,4,9`.

### 3. Dynamic P/E-Core Count

#### 3.1. WMI Operations

All operations use the raw `ATKACPI` transport from Module 2.

| Operation | Method | Device ID | Argument |
| --- | --- | ---: | --- |
| Read maximum | `DSTS` | `0x001200D3` | none |
| Read firmware state | `DSTS` | `0x001200D2` | none |
| Write new pair | `DEVS` | `0x001200D2` | `pcore \| (ecore << 8)` |

Both `DSTS` responses use the same format:

| Bits | Meaning |
| --- | --- |
| `0..7` | Number of P-cores |
| `8..15` | Number of E-cores |
| `16` | Supported/valid |
| `17..31` | Unused |

Parsing example:

```text
function decode_core_pair(raw):
    if raw is a known DSTS error sentinel:
        return UNSUPPORTED
    if (raw & 0x00010000) == 0:
        return UNSUPPORTED

    return {
        pcore: raw & 0xFF,
        ecore: (raw >> 8) & 0xFF
    }
```

The error sentinel must be checked before bit `16`.
`0xFFFFFFFE` also has bit `16` set; checking only that bit
incorrectly decodes it as `P=254`, `E=255`.

#### 3.2. Runtime capability

The function is considered available only after two successful reads:

```text
maximum = decode_core_pair(DSTS(0x001200D3))
firmware_state = decode_core_pair(DSTS(0x001200D2))

supported =
    maximum is valid
    and firmware_state is valid
    and maximum.pcore >= 4
    and firmware_state.pcore >= 4
    and firmware_state.pcore <= maximum.pcore
    and firmware_state.ecore <= maximum.ecore
```

Armoury checks only transport success and the valid bit in both responses.
Range checks from the final part should be performed when constructing a public
API so that a corrupted response cannot become a valid state.

Minimums are not read from BIOS:

| Field | Value |
| --- | ---: |
| `MinPCore` | `4` |
| `MinECore` | `0` |

Maximums always come from `DSTS 0x001200D3`.

#### 3.3. Write

`DEVS` value:

```text
bits  0..7   requested P-core count
bits  8..15  requested E-core count
bits 16..31  0
```

Encoding:

```text
function encode_core_pair(pcore, ecore):
    require pcore is in 0..255
    require ecore is in 0..255
    return (pcore & 0xFF) | ((ecore & 0xFF) << 8)
```

Checks before sending:

```text
require dynamic_core_supported
require 4 <= requested_pcore <= maximum.pcore
require 0 <= requested_ecore <= maximum.ecore

if requested pair == firmware_state and no change is pending:
    return UNCHANGED
```

After validation:

```text
raw_response = DEVS(
    device_id = 0x001200D2,
    value = encode_core_pair(requested_pcore, requested_ecore))
```

The examined Armoury branch considers transport success alone sufficient and
does not check `raw_response`. This must not be treated as hardware
acknowledgement.

The Linux core-count path applies this command-specific check:

```text
require response length >= 4
status = read_u32_le(response)

if status > 1:
    return FirmwareRejected(status)
```

Values `0` and `1` are not treated as errors for this command; they still do not
confirm the active topology before reboot.

#### 3.4. States Before and After Reboot

A core-count change takes effect after reboot. Four states must not be
collapsed into one field:

| State | Source |
| --- | --- |
| `maximum` | `DSTS 0x001200D3` |
| `firmware_state` | `DSTS 0x001200D2` |
| `pending_request` | Last accepted userspace write |
| `active_topology` | CPU topology seen by the OS after boot |

After a successful send:

```text
pending_request = requested pair
requires_reboot = true
do not change active_topology
reject another core-count write until reboot
```

Armoury waits `300 ms` and requests a forced reboot immediately after
transport success. These `300 ms` are not the setting-application time or
readback delay.

Safe sequence for a system service:

```text
function set_dynamic_cores(requested):
    maximum, firmware_state = probe_dynamic_cores()
    validate requested against 4/0 and maximum

    lock core-count endpoint
    require no pending request

    raw_response = DEVS(
        0x001200D2,
        encode_core_pair(requested.pcore, requested.ecore))

    require raw_response contains u32 status
    require status <= 1
    pending_request = requested
    requires_reboot = true

    return REBOOT_REQUIRED
```

Reboot should be initiated after explicit user confirmation, not inside the
low-level setter.

After the next boot:

```text
configured = decode_core_pair(DSTS(0x001200D2))
active = read CPU topology from OS

if configured is valid and active agrees with configured:
    clear pending_request
else:
    preserve mismatch/error state
```

`DSTS 0x001200D2` does not replace reading the OS's active topology.

#### 3.5. Profile Representation

The Intel profile contains:

| Field | Type | Default |
| --- | --- | ---: |
| `SupportDynamicCore` | bool | `false` |
| `PCore` | uint | `4` |
| `ECore` | uint | `0` |

Example:

```xml
<ThrottlePluginCPUSettings
    Vendor="Intel"
    SupportDynamicCore="true"
    PCore="6"
    ECore="8" />
```

`SupportDynamicCore` in XML permits a specific recipe to use the parameters,
but does not replace the runtime probe using two `DSTS` calls. `PCore` and `ECore`
are always written to the profile; the Armoury setter raises `PCore < 4` to `4`.

### 4. Profile Recipe Application Order

In the examined path, hardware settings are applied in this order:

```text
1. CPU tuning
2. GPU tuning
3. firmware thermal policy
4. fan range or manual fan curves
5. additional recipe parameters
```

Each step may complete independently. The result of a full application must
contain the status of every subsystem:

```text
ApplyResult
    cpu_tuning
    gpu_tuning
    thermal_policy
    fan_cpu
    fan_gpu
    fan_system
    whisper
    reboot_required
```

After a partial failure, firmware writes that were already accepted are not
rolled back automatically. For a value with a getter, readback follows the write.

### 5. Complete Initialization Algorithm

```text
function initialize_performance_capabilities():
    thermal_raw = DSTS(0x00120075)

    if thermal_raw is valid:
        thermal_capability = thermal_raw & 0x0F
        supported_mode_count =
            3 if (thermal_capability & 0x02) != 0 else 2
    else:
        thermal_capability = NONE
        supported_mode_count = 0

    max_raw = DSTS(0x001200D3)
    state_raw = DSTS(0x001200D2)

    maximum = decode_core_pair(max_raw)
    firmware_state = decode_core_pair(state_raw)

    dynamic_core_supported =
        maximum is valid
        and firmware_state is valid
        and 4 <= firmware_state.pcore <= maximum.pcore
        and firmware_state.ecore <= maximum.ecore

    return {
        supported_mode_count,
        thermal_capability,
        dynamic_core_supported,
        min_pcore: 4,
        min_ecore: 0,
        maximum,
        firmware_state,
        active_topology: read CPU topology from OS
    }
```

### 6. Unresolved Values

| Field or operation | Unresolved part |
| --- | --- |
| `DSTS 0x00120075`, bits other than `0x02` in the low nibble | Meaning of the individual capability bits |
| Thermal policy getter | The currently active policy is not retrieved by this path |
| `DSTS 0x001200D2` immediately after `DEVS`, before reboot | Whether it returns pending configuration or boot-applied configuration |
| `DEVS 0x001200D2` response | The Linux path rejects `> 1`; the difference in success semantics between values `0` and `1` is unresolved |
| Active core topology | Determined by the OS; the ASUS WMI format does not describe it unambiguously |

---

## Module 5. Fans

### 1. Control Interfaces

Built-in fans use two different WMI contracts:

| Contract | CPU | GPU | System |
| --- | ---: | ---: | ---: |
| 16-byte fan curve | `0x00110024` | `0x00110025` | `0x00110032` |
| Curve lower limits | `0x00110026` | `0x00110027` | `0x00110033` |
| Raw PWM range | `0x00110022` | `0x00110023` | none |

Selectors:

| Selector | Fan |
| ---: | --- |
| `0` | CPU |
| `1` | GPU |
| `2` | System/middle |

Other selectors do not belong to this firmware path. An external docking/eGPU
fan uses a separate controller API.

### 2. Fan-Curve Format

A curve always occupies `16` bytes:

| Offset | Size | Type | Value |
| ---: | ---: | --- | --- |
| `0x00` | `8` | `u8[8]` | Temperatures in °C |
| `0x08` | `8` | `u8[8]` | Duty in percent, `0..100` |

Logical structure:

```text
FanCurve
    temperature_c[8]
    duty_percent[8]
```

Points are paired by index:

```text
point[i] = {
    temperature_c: curve[i],
    duty_percent: curve[8 + i]
}
```

In the wire format, duty is stored as a percentage, not on the `0..255` PWM scale.

Conversion for Linux hwmon:

```text
pwm_0_255 = floor(255 * duty_percent / 100)
duty_percent = floor(100 * pwm_0_255 / 255)
```

The public setter must accept exactly eight temperatures and eight duty values.
Each duty value is constrained to `0..100`.

### 3. Factory curves

#### 3.1. Indices

| Profile index | Curve |
| ---: | --- |
| `0` | Silent |
| `1` | Default/Performance |
| `2` | Turbo |

Most examined branches read indices `0`, `1`, and `2`.
One platform branch reads only `0` and `1`. The firmware helper itself does not
constrain the index, so the list of expected indices must be defined by the
detected platform capability.

#### 3.2. Request

The read uses indexed raw `DSTS`:

```text
method         = DSTS
payload_length = 8
payload[0:4]   = curve_table_id, u32 LE
payload[4:8]   = profile_index, u32 LE
expected reply = exactly 16 bytes
```

Complete ATKACPI input:

| Offset | Size | Value |
| ---: | ---: | --- |
| `0x00` | `4` | `DSTS`, bytes `44 53 54 53` |
| `0x04` | `4` | Payload length `08 00 00 00` |
| `0x08` | `4` | Curve table ID, little-endian |
| `0x0C` | `4` | Profile index, little-endian |

CPU/Turbo example:

```text
44 53 54 53  08 00 00 00  24 00 11 00  02 00 00 00
```

Algorithm:

```text
function read_factory_curve(fan, profile_index):
    id = curve_table_id(fan)
    if id is NONE:
        return UNSUPPORTED

    response = raw_atkacpi(
        method = DSTS,
        payload = le32(id) || le32(profile_index))

    require transport success
    require response length == 16

    curve = decode_curve(response)
    require every duty_percent in 0..100
    return curve
```

The table response is a raw byte buffer. The scalar validity-bit `16`
check is not applied to it.

CPU/Turbo validation fixture:

```text
28 30 30 3A 3E 42 42 46  0E 1E 1E 29 34 3E 3E 45
```

It decodes to:

```text
temperature_c = [40, 48, 48, 58, 62, 66, 66, 70]
duty_percent  = [14, 30, 30, 41, 52, 62, 62, 69]
```

This is a format example, not a universal curve for every model.

### 4. Curve Lower Limits

#### 4.1. Request

Each fan uses its corresponding lower-limit ID:

```text
method         = DSTS
payload_length = 4
payload[0:4]   = lower_limit_id, u32 LE
expected reply = exactly 8 bytes
```

CPU example:

```text
44 53 54 53  04 00 00 00  26 00 11 00
```

Response:

```text
lower_limit_percent[8]
```

Each byte defines the minimum permitted duty for the point at the same index.
The unit is percent, `0..100`.

#### 4.2. Application

```text
function apply_lower_limits(curve, lower_limit):
    for i in 0..7:
        curve.duty_percent[i] =
            max(curve.duty_percent[i], lower_limit[i])
    return curve
```

Temperatures are not modified.

The original Armoury helper zero-pads a short response and reports
the requested length instead of the actual `BytesReturned`. In an independent
implementation, a response is accepted only if its actual length is `8` bytes.

### 5. Fan-Curve Capability Discovery

For each selector:

```text
function probe_fan_curve(fan, factory_indices):
    lower = read_lower_limits(fan)
    require lower contains exactly 8 valid percentage bytes

    curves = []
    for index in factory_indices:
        curve = read_factory_curve(fan, index)
        require curve is valid
        curves[index] = apply_lower_limits(curve, lower)

    return {
        supported: true,
        lower_limit_percent: lower,
        factory_curves: curves
    }
```

Armoury enables the capability when all expected factory curves are read
successfully, even if the lower-limit read failed. For an implementation that
uses lower limits to validate writes, a successful eight-byte response must
be part of the capability probe.

Curve checks before exposure:

```text
response length == 16
all duty values are in 0..100
all lower limits are in 0..100
temperature points do not decrease
duty points do not decrease
```

The final two checks are safe constraints for the public API.
The firmware wire format itself permits any `u8` values.

### 6. Writing a User Curve

#### 6.1. Request

The write uses raw block `DEVS`:

```text
method         = DEVS
payload_length = 20
payload[0:4]   = curve_table_id, u32 LE
payload[4:20]  = curve[16]
```

Complete ATKACPI input:

| Offset | Size | Value |
| ---: | ---: | --- |
| `0x00` | `4` | `DEVS`, bytes `44 45 56 53` |
| `0x04` | `4` | Payload length `14 00 00 00` |
| `0x08` | `4` | Curve table ID |
| `0x0C` | `16` | Fan curve |

CPU example:

```text
44 45 56 53  14 00 00 00  24 00 11 00
28 30 30 3A  3E 42 42 46  0E 1E 1E 29  34 3E 3E 45
```

The write packet contains no `profile_index`. It writes the active user curve
for the selected fan; indexed `DSTS` continues to read factory
curves.

#### 6.2. Validation

```text
function validate_user_curve(curve, lower_limit):
    require len(curve.temperature_c) == 8
    require len(curve.duty_percent) == 8

    for i in 0..7:
        require 0 <= curve.temperature_c[i] <= 255
        require 0 <= curve.duty_percent[i] <= 100
        require curve.duty_percent[i] >= lower_limit[i]

    for i in 1..7:
        require curve.temperature_c[i] >= curve.temperature_c[i - 1]
        require curve.duty_percent[i] >= curve.duty_percent[i - 1]
```

Wire bytes:

```text
encode(curve) =
    curve.temperature_c[0..7]
    || curve.duty_percent[0..7]
```

#### 6.3. Sending

```text
function write_user_curve(fan, curve):
    capability = probe/cache for fan
    validate_user_curve(curve, capability.lower_limit_percent)

    response = raw_atkacpi(
        method = DEVS,
        payload = le32(curve_table_id(fan)) || encode(curve))

    require transport success
    return ACCEPTED_WITHOUT_FIRMWARE_ACK
```

Armoury ignores the output buffer for this operation. No confirmed success value
or getter for the active user curve exists in the identified path. Reading factory
index `0`, `1`, or `2` is not write readback.

### 7. Enabling and Disabling a Custom Curve

There is no separate `enable custom curve` command for CPU/GPU/System. Writing
the curve activates the user table.

Manual sequence:

```text
write thermal policy:
    AC Manual -> DEVS(0x00120075, 1)
    DC Manual -> DEVS(0x00120075, 0)

for fan in [CPU, GPU, System]:
    apply selected fan operation
```

Factory control is restored by writing thermal policy `0`, `1`, or `2`
again when applying a non-Manual recipe. Reading a factory curve
does not switch modes.

The thermal-policy write and subsequent fan writes must run within one
serialized WMI transaction at the service layer:

```text
lock performance-controller writes
set thermal policy
write every selected fan setting
unlock
```

### 8. Manual Operation Type

For each built-in fan, the profile stores:

| Type | Action |
| ---: | --- |
| `0` | Write nothing |
| `1` | Write raw PWM range |
| `2` | Write 16-byte curve |

Type `1` is available only for CPU and GPU. Only type
`2`.

```text
function apply_manual_fan(fan, operation):
    switch operation.type:
        case 0:
            return SKIPPED

        case 1:
            require fan == CPU or fan == GPU
            return write_fan_range(fan, operation.range)

        case 2:
            return write_user_curve(fan, operation.curve)

        default:
            return INVALID
```

### 9. Raw PWM range

#### 9.1. Device IDs and Units

| Fan | Device ID |
| --- | ---: |
| CPU | `0x00110022` |
| GPU | `0x00110023` |

Values use raw PWM `0..255`, not RPM or percentages.

```text
raw_pwm = floor(percent * 255 / 100)
percent = floor(raw_pwm * 100 / 255)
```

#### 9.2. Reading the Firmware Maximum

Scalar query:

```text
DSTS(0x00110022)  // CPU
DSTS(0x00110023)  // GPU
```

Response:

| Bits | Meaning |
| --- | --- |
| `0..7` | Firmware maximum in raw PWM |
| `16` | Supported/valid |
| remaining | Unused |

Parsing:

```text
function read_fan_range_max(fan):
    raw = DSTS(range_id(fan))
    reject known DSTS error sentinels
    require (raw & 0x00010000) != 0
    return raw & 0xFF
```

Fixtures scalar parser:

```text
FF 00 01 00 -> maximum = 255, valid bit set
FE FF FF FF -> unsupported
```

Armoury queries the GPU only after transport success for the CPU query, even if
the CPU valid bit is clear. An independent probe should check CPU and GPU
separately.

#### 9.3. Writing a Range

Scalar `DEVS` value:

| Bits | Meaning |
| --- | --- |
| `0..7` | Lower raw PWM |
| `8..15` | Upper raw PWM |
| `16..31` | `0` |

```text
packed = lower | (upper << 8)
DEVS(range_id(fan), packed)
```

CPU example, `lower=64`, `upper=255`:

```text
44 45 56 53  08 00 00 00  22 00 11 00  40 FF 00 00
```

Validation:

```text
require 0 <= lower <= 255
require 0 <= upper <= 255
require lower <= upper
```

In the identified Armoury path, the response is only logged. The exact firmware
success value is unknown. `DSTS 0x00110022/23` returns the maximum, not the
written pair, and therefore is not range readback.

### 10. Auto Fan

Auto Fan constructs a normal range:

```text
lower = 0
upper = cached firmware maximum

if upper == 0:
    upper = 255
```

Algorithm:

```text
function write_fan_range(fan, setting):
    if setting.auto:
        maximum = cached/read DSTS(range_id(fan))
        lower = 0
        upper = maximum if maximum != 0 else 255
    else:
        lower = setting.lower_raw_pwm
        upper = setting.upper_raw_pwm

    require 0 <= lower <= upper <= 255

    response = DEVS(
        range_id(fan),
        lower | (upper << 8))

    require transport success
    return ACCEPTED_WITHOUT_DEFINED_FIRMWARE_ACK
```

Auto Fan has no separate firmware boolean in this path. The `auto` flag is
needed by userspace to reconstruct the `0/maximum` pair.

### 11. Saved User Curves

Armoury stores separate selections for AC and DC:

| Selector | Prefix |
| ---: | --- |
| `0` | `Cpu` |
| `1` | `Gpu` |
| `2` | `System` |
| `3` | `EGpu` |

Selector `3` exists only in storage helpers and does not add eGPU to the
described WMI IDs.

Active user-slot index:

```text
<Prefix>FanCurveIndex
<Prefix>DCFanCurveIndex
```

Table:

```text
<Prefix>FanCurveTable<slot>
<Prefix>DCFanCurveTable<slot>
```

Examples:

```text
CpuFanCurveTable0
CpuDCFanCurveTable2
SystemFanCurveTable1
EGpuDCFanCurveTable0
```

Registry path:

```text
HKLM\SOFTWARE\ASUS\ARMOURY CRATE Service\ThrottlePlugin\ROG ATKStatus
```

The storage table may have any size, but only its first `16` bytes are sent
to firmware. If there is no saved user curve, Armoury substitutes the factory
curve from the first available profile index.

The saved slot, Auto Fan setting, and lower/upper range are not live firmware
state.

### 12. Saved Range Settings

| Field | AC | DC |
| --- | --- | --- |
| CPU lower | `CPULowerLimitSpeed` | `CPUDCLowerLimitSpeed` |
| CPU upper | `CPUUpperLimitSpeed` | `CPUDCUpperLimitSpeed` |
| GPU lower | `GPULowerLimitSpeed` | `GPUDCLowerLimitSpeed` |
| GPU upper | `GPUUpperLimitSpeed` | `GPUDCUpperLimitSpeed` |
| CPU Auto | `CPUIsAutoFan` | `CPUDCIsAutoFan` |
| GPU Auto | `GPUIsAutoFan` | `GPUDCIsAutoFan` |

All values are `DWORD` entries in `ROG ATKStatus`. Writing these fields alone
does not send a WMI command.

### 13. Complete Algorithm

```text
function initialize_fans(platform):
    for fan in [CPU, GPU, System]:
        ids = curve_ids(fan)
        lower = read_exact_8_byte_lower_limit(ids.lower)

        factory = {}
        for profile_index in platform.factory_fan_profile_indices:
            curve = read_exact_16_byte_curve(ids.curve, profile_index)
            validate curve
            factory[profile_index] =
                apply_lower_limits(curve, lower)

        expose curve capability only if every required read succeeded

    for fan in [CPU, GPU]:
        maximum = read_fan_range_max(fan)
        expose range capability independently for that fan
```

```text
function apply_manual_fans(profile, power_source):
    policy = 1 if power_source == AC else 0

    lock performance-controller writes
    try:
        require DEVS(0x00120075, policy) == 1

        results = {}
        for fan in [CPU, GPU, System]:
            results[fan] =
                apply_manual_fan(fan, profile.operation[fan])

        return results
    finally:
        unlock
```

When switching to a non-Manual profile:

```text
write the selected thermal policy again
do not resend the saved user curve
```

### 14. Unresolved Values

| Field or operation | Unresolved part |
| --- | --- |
| Curve monotonicity | Exact EC restrictions on equal/decreasing points |
| Temperature `u8` | Practical maximum for a specific controller |
| Curve `DEVS` response | Firmware acknowledgement is ignored by Armoury |
| Active user curve | No getter/readback found |
| Range `DEVS` response | Command-specific success value is unknown |
| Written range | `DSTS 0x00110022/23` returns the maximum, not the current pair |
| Lower-limit response | Actual responses shorter than eight bytes were not examined |
| Factory profile count | Mapping of the platform branch with indices `0,1` instead of `0,1,2` to specific models |

---

## Module 6. Whisper and Core Control

### 1. Whisper Components

Whisper consists of four independent states:

| State | Backend |
| --- | --- |
| Platform Whisper support and enable | ASUS WMI `0x0012007A` |
| Dynamic Minimum FPS support and enable | ASUS WMI `0x00090022` |
| Boundary status Dynamic Minimum FPS | ASUS WMI `0x00090023` |
| SPL limit and minimum FPS | NVIDIA adapter vendor API |

ASUS WMI writes do not carry `SplLimit` or `MinFps`. Full enablement
requires both the platform switch and the vendor GPU operation.

### 2. Platform Whisper

#### 2.1. Capability

```text
method    = DSTS
device_id = 0x0012007A
```

```text
function probe_platform_whisper():
    raw = DSTS(0x0012007A)
    reject transport failure
    reject known DSTS error sentinels
    return (raw & 0x00010000) != 0
```

The low response byte is unused. This request confirms support but does not
return the current `enabled` state.

#### 2.2. Enable

```text
method    = DEVS
device_id = 0x0012007A
value     = 0 | 1
```

```text
function set_platform_whisper(enabled):
    response = DEVS(0x0012007A, 1 if enabled else 0)
    return transport_ok and response == 1
```

### 3. Dynamic Minimum FPS

#### 3.1. Capability

Support requires two valid `DSTS` responses:

| Device ID | Purpose |
| ---: | --- |
| `0x00090022` | Dynamic enable |
| `0x00090023` | Boundary status |

```text
function probe_dynamic_whisper():
    enable_raw = DSTS(0x00090022)
    status_raw = DSTS(0x00090023)

    enable_valid =
        transport succeeded
        and enable_raw is not an error sentinel
        and (enable_raw & 0x00010000) != 0

    status_valid =
        transport succeeded
        and status_raw is not an error sentinel
        and (status_raw & 0x00010000) != 0

    return enable_valid and status_valid
```

The low 16 bits of both probe responses are not interpreted. They are not
readback of previously written enable/status values.

#### 3.2. Enable and Status

```text
DEVS(0x00090022, enabled ? 1 : 0)
DEVS(0x00090023, status)
```

Both operations are accepted only when `response == 1`.

Known status values:

| Status | Meaning |
| ---: | --- |
| `0` | A new Whisper record was selected; dynamic minimum FPS was reset |
| `1` | An increase exceeded the upper bound and was clamped |
| `2` | A decrease exceeded the lower bound and was clamped |

### 4. Whisper record

Armoury uses these exact names:

```text
Manual Mode 1
Manual Mode 2
Slient
Balance
Balance PD 100W
Windows
```

`Slient` is the original spelling in the configuration.

Record fields:

| Field | Purpose |
| --- | --- |
| `Name` | Selection key |
| `IsSupported` | Runtime/config support |
| `IsEnabled` | Enable Whisper |
| `IsSupporDynamicRange` | Allow Dynamic Minimum FPS |
| `SplLimit` | Vendor GPU SPL limit |
| `MinFps` | Initial minimum FPS |
| `HighBoundFps` | Upper dynamic bound |
| `LowBoundFps` | Lower dynamic bound |
| `FpsOffset` | Increase/decrease step |

`IsSupporDynamicRange` becomes true only for the exact name
`Balance PD 100W`.

Support-flag conditions:

| Record | Condition |
| --- | --- |
| `Manual Mode 1/2` | `SupportManualMode` |
| `DC Manual Mode 1/2` | `SupportDCManualMode && SupportManualMode` |

The discovered six-entry record list contains no `DC Manual Mode 1/2` rows,
although branches that handle them are present.

Required when importing XML:

```text
IsEnabled
SplLimit
MinFps
```

Dynamic fields may be absent:

```text
HighBoundFps
LowBoundFps
FpsOffset
```

### 5. Dynamic Record Validation

Dynamic Minimum FPS is enabled only for `Balance PD 100W`:

```text
function valid_dynamic_record(record):
    return
        record.Name == "Balance PD 100W"
        and record.IsEnabled
        and record.FpsOffset > 0
        and record.HighBoundFps > 0
        and record.LowBoundFps > 0
        and record.HighBoundFps >= record.LowBoundFps
        and record.HighBoundFps >= record.MinFps
        and record.MinFps >= record.LowBoundFps
```

Initialization:

```text
function initialize_dynamic_min_fps(config):
    if not config.SupportWhisperMode:
        return UNSUPPORTED
    if not probe_dynamic_whisper():
        return UNSUPPORTED

    record = find exact name "Balance PD 100W"
    if not valid_dynamic_record(record):
        return DISABLED

    require DEVS(0x00090022, 1) == 1

    state = {
        enabled: true,
        current_min_fps: record.MinFps,
        default_min_fps: record.MinFps,
        high_bound_fps: record.HighBoundFps,
        low_bound_fps: record.LowBoundFps,
        fps_offset: record.FpsOffset,
        record_name: record.Name
    }

    return state
```

Armoury sets local `enabled` before checking the `DEVS` result. In an
implementation, the state changes only after firmware acknowledgement.

### 6. Vendor GPU operation

Logical adapter-backend call:

```text
set_gpu_whisper(enable, spl_limit, min_fps)
```

For an enabled record:

```text
set_gpu_whisper(1, record.SplLimit, record.MinFps)
```

For a disabled or absent record:

```text
set_gpu_whisper(0, 0, 0)
```

One interface is used for both the internal NVIDIA adapter and eGPU; the
selected adapter and record set change.

The wire/API contract inside the NVIDIA backend for this operation was not
recovered. The ASUS platform half can therefore be implemented independently,
but `SplLimit/MinFps` cannot be considered applied without a separate NVIDIA backend.

### 7. Applying Whisper

```text
function apply_whisper(recipe, power_source, gpu_layout):
    record = select_whisper_record(
        recipe,
        power_source,
        gpu_layout)

    if record is NONE:
        require set_platform_whisper(false)
        require set_gpu_whisper(0, 0, 0)
        return DISABLED

    validate record

    require set_platform_whisper(record.IsEnabled)

    if record.IsEnabled:
        require set_gpu_whisper(
            1,
            record.SplLimit,
            record.MinFps)
    else:
        require set_gpu_whisper(0, 0, 0)
```

The platform switch and GPU operation must return separate statuses. If only
one succeeds, the state is partially applied.

### 8. Increase/Decrease Dynamic Minimum FPS

#### 8.1. Increase

```text
function increase_min_fps(state, record):
    require state.enabled
    require record.Name == "Balance PD 100W"
    require record.IsEnabled

    next = state.current_min_fps + state.fps_offset

    if next <= state.high_bound_fps:
        state.current_min_fps = next
    else:
        state.current_min_fps = state.high_bound_fps
        require DEVS(0x00090023, 1) == 1

    require set_gpu_whisper(
        1,
        record.SplLimit,
        state.current_min_fps)
```

If the step lands exactly on `HighBoundFps`, status `1` is not sent.

#### 8.2. Decrease

```text
function decrease_min_fps(state, record):
    require state.enabled
    require record.Name == "Balance PD 100W"
    require record.IsEnabled

    next = state.current_min_fps - state.fps_offset

    if next >= state.low_bound_fps:
        state.current_min_fps = next
    else:
        state.current_min_fps = state.low_bound_fps
        require DEVS(0x00090023, 2) == 1

    require set_gpu_whisper(
        1,
        record.SplLimit,
        state.current_min_fps)
```

If the step lands exactly on `LowBoundFps`, status `2` is not sent.

#### 8.3. Record Change and Shutdown

When the name changes:

```text
state.record_name = new_record.Name
state.current_min_fps = new_record.MinFps
require DEVS(0x00090023, 0) == 1
```

When the service shuts down:

```text
if state.enabled:
    require DEVS(0x00090022, 0) == 1
```

### 9. BIOS per-core raw controls

#### 9.1. Device IDs

| Operation | Device ID |
| --- | ---: |
| Current raw value by index | `0x0012007B` |
| Maximum raw value by index | `0x001200D1` |
| OC Rule Controller | `0x0012007D` |

Index domain in use:

```text
0..7
```

#### 9.2. Indexed read

Request:

| Offset | Size | Value |
| ---: | ---: | --- |
| `0x00` | `4` | `DSTS` |
| `0x04` | `4` | Payload length `8` |
| `0x08` | `4` | Device ID |
| `0x0C` | `4` | Zero-extended `u8` index |

Current/index `3` example:

```text
44 53 54 53  08 00 00 00  7B 00 12 00  03 00 00 00
```

Maximum/index `3` example:

```text
44 53 54 53  08 00 00 00  D1 00 12 00  03 00 00 00
```

Response:

| Bits | Meaning |
| --- | --- |
| `0..7` | Raw current or raw maximum |
| `16` | Supported/valid |
| remaining | Unused |

```text
function read_per_core(device_id, index):
    require 0 <= index <= 7

    raw = indexed_DSTS(device_id, index)
    reject transport failure
    reject known DSTS error sentinels
    require (raw & 0x00010000) != 0

    return raw & 0xFF
```

`255` in local output before a successful maximum read is a helper default,
not a confirmed firmware maximum.

#### 9.3. Per-index capability

```text
function probe_per_core():
    result = []

    for index in 0..7:
        current = read_per_core(0x0012007B, index)
        maximum = read_per_core(0x001200D1, index)

        result[index] = {
            readable: current is valid,
            current_raw: current?,
            maximum_raw: maximum?,
            writable:
                current is valid and maximum is valid
        }

    return result
```

Support is determined separately for each index.

#### 9.4. Write

Both `u8` values are packed into one scalar:

| Bits | Meaning |
| --- | --- |
| `0..7` | Index |
| `8..15` | Raw value |
| `16..31` | `0` |

```text
packed = index | (value << 8)
DEVS(0x0012007B, packed)
```

Example: `index=3`, `value=48`:

```text
44 45 56 53  08 00 00 00  7B 00 12 00  03 30 00 00
```

Armoury considers the operation successful based on the transport result and ignores firmware
response.

Safe raw write:

```text
function write_per_core(index, value):
    capability = per_core[index]

    require capability.writable
    require 0 <= value <= 255
    require value <= capability.maximum_raw
    require oc_rule.controlled_by_ap

    response = DEVS(
        0x0012007B,
        index | (value << 8))

    require transport success

    readback = read_per_core(0x0012007B, index)
    require readback == value
```

Readback confirms only the raw byte.

#### 9.5. Profile records

The profile contains eight values:

```text
BIOS Per-Core 0
BIOS Per-Core 1
BIOS Per-Core 2
BIOS Per-Core 3
BIOS Per-Core 4
BIOS Per-Core 5
BIOS Per-Core 6
BIOS Per-Core 7
```

Sentinel for an absent value:

```text
-9999
```

On load:

```text
for index in 0..7:
    configured = profile.per_core[index]

    if configured == -9999:
        continue

    maximum = read_per_core(0x001200D1, index)
    if maximum is valid and configured > maximum:
        profile.per_core[index] = maximum
```

On application:

```text
if OCControlByAP and profile.PerCoreSupported:
    for index in 0..7:
        if runtime capability[index].writable
           and profile.per_core[index] != -9999:
            write_per_core(index, profile.per_core[index])
```

#### 9.6. Raw-Value Semantics

Only the following are confirmed:

```text
selector range = 0..7
current raw    = DSTS(0x0012007B, index) & 0xFF
maximum raw    = DSTS(0x001200D1, index) & 0xFF
write raw      = DEVS(0x0012007B, index | value << 8)
```

The following are unresolved:

```text
mapping of index to a physical core or active-core bucket
physical unit of the value
minimum
step
whether every integer between minimum and maximum is valid
```

Until these fields are established, the interface can only be called a raw
per-index control. Labels such as `ratio`, `MHz`, or `active cores` do not
follow from this contract.

### 10. OC Rule Controller

#### 10.1. Read

```text
raw = DSTS(0x0012007D)
```

| Field | Parsing |
| --- | --- |
| Supported | `(raw & 0x00010000) != 0` |
| Controlled by application | `(raw & 0xFF) == 1` |
| Display per-core controls | `((raw >> 8) & 0xFF) == 0` |

```text
function read_oc_rule_controller():
    raw = DSTS(0x0012007D)
    reject transport failure
    reject known DSTS error sentinels
    require (raw & 0x00010000) != 0

    return {
        controlled_by_ap: (raw & 0xFF) == 1,
        display_per_core: ((raw >> 8) & 0xFF) == 0
    }
```

#### 10.2. Write

```text
DEVS(0x0012007D, control_by_application ? 1 : 0)
```

Armoury checks only the transport result. For confirmation, `DSTS` is repeated
and `controlled_by_ap` is compared.

### 11. Firmware Max Core

#### 11.1. Probe

```text
method    = DSTS
device_id = 0x001200C3
```

Request:

```text
44 53 54 53  04 00 00 00  C3 00 12 00
```

Response:

| Bits | Meaning |
| --- | --- |
| `0..15` | Maximum-core percentage |
| `16` | Supported/valid |
| remaining | Unused |

```text
function read_firmware_max_core_percent():
    raw = DSTS(0x001200C3)
    reject transport failure
    reject known DSTS error sentinels
    require (raw & 0x00010000) != 0

    value = raw & 0xFFFF
    require value <= 100
    return value
```

No firmware setter for this ID exists in the identified path.

### 12. Windows core-parking backend

Armoury passes the firmware value from `0x001200C3` to Windows
`Processor core parking maximum cores`. It is the percentage of logical processors
within each NUMA node that may be unparked; it is not a physical-core
count.

GUIDs:

| Role | GUID |
| --- | --- |
| Processor power subgroup | `54533251-82be-4824-96c1-47b60b740d00` |
| Core parking maximum cores | `ea062031-0e34-4ff1-9b6d-eb1059334028` |

Power scheme table:

| Selector | Scheme GUID | Profile suffix |
| ---: | --- | --- |
| default | `381b4222-f694-41f0-9685-ff5bb260df2e` | Balanced fallback |
| `1` | `64a64f24-65b9-4b56-befd-5ec1eaced9b3` | `_PSPowerScheme.pwcfg` |
| `2` | `6fecc5ae-f350-48a5-b669-b472cb895ccf` | `_HPPowerScheme.pwcfg` |
| `4` | `27fa6203-3987-4dcc-918d-748559d549ec` | `_BAPowerScheme.pwcfg` |
| `0x10000` | `ee2528d8-0c7d-4ae0-b9c5-45cce8177a45` | `_PSPowerScheme_PD.pwcfg` |
| `0x20000` | `62346f4c-22a8-45c0-adf0-24a1cb9f2739` | `_HPPowerScheme_PD.pwcfg` |
| `0x40000` | `db6638c8-3605-4d77-aa4d-df84a49947ac` | `_BAPowerScheme_PD.pwcfg` |

For selector `4`, the following is checked:

```text
%COMMON_APPDATA%\ASUS\ARMOURY CRATE Config\Data\
    <BaseBoardProduct>_BAPowerScheme.pwcfg
```

If the file is absent, selector `2` is used.

#### 12.1. Write

```text
function set_windows_max_core_percent(scheme_selector, value):
    require 0 <= value <= 100

    active_guid = PowerGetActiveScheme()
    requested_guid = scheme_guid(scheme_selector)
    require active_guid == requested_guid

    ac_ok = PowerWriteACValueIndex(
        active_guid,
        PROCESSOR_SUBGROUP,
        CORE_PARKING_MAX_CORES,
        value)

    dc_ok = PowerWriteDCValueIndex(
        active_guid,
        PROCESSOR_SUBGROUP,
        CORE_PARKING_MAX_CORES,
        value)

    require ac_ok and dc_ok
    require PowerSetActiveScheme(active_guid) succeeded
```

Armoury continues if at least one of the AC/DC writes succeeds. A complete
backend must report partial failure or require both writes to succeed.

#### 12.2. Value Selection

The operation is used for recipes `1`, `2`, and `9`. It is also used for `3`
and `4` if the ASUS balanced scheme is unavailable.

```text
function core_parking_value(recipe):
    if recipe == SILENT or recipe == PERFORMANCE:
        return read_firmware_max_core_percent()

    if recipe == DC_MANUAL:
        return 100

    if not asus_balanced_scheme_available
       and (recipe == TURBO or recipe == AC_MANUAL):
        return 100

    return NONE
```

On Linux, `DSTS 0x001200C3` remains a firmware-provided policy value. Applying it
through CPU hotplug, cpuset, or another mechanism must be handled by a separate
OS backend with its own readback; there is no ASUS WMI write for this ID.

### 13. Unresolved Values

| Field or operation | Unresolved part |
| --- | --- |
| Platform Whisper `DSTS` low byte | Current enabled state is not read |
| Dynamic `DSTS` low 16 bits | Current enable/status state is not read |
| NVIDIA `set_gpu_whisper` | Vendor command ID, units, and wire contract |
| Whisper record selection | Complete recipe/power-source/GPU-layout-to-record table |
| Per-core index `0..7` | Physical meaning of the selector |
| Per-core raw value | Unit, minimum, step, and semantics |
| Per-core/OC `DEVS` responses | Firmware acknowledgement is ignored by Armoury |
| Firmware Max Core | ASUS setter is absent; applied through OS policy |
| Recipe → power-scheme selector | Complete selector-choice table was not recovered |

---

## Module 7. Intel Manual Tuning

### 1. Backends

An Intel profile combines four different mechanisms:

| Group | Backend |
| --- | --- |
| Core/cache ratios, voltages, IccMax, desktop turbo power | Intel XTU SDK |
| Notebook PL1/PL2 | ASUS WMI |
| Firmware `VCoreOffset` | ASUS WMI |
| BIOS per-core raw controls | ASUS WMI, Module 6 |

XTU `Core Voltage Offset` and firmware `VCoreOffset` are separate parameters.

### 2. Modes

| Mode | Value |
| --- | ---: |
| Windows | `0` |
| Silent/Saves | `1` |
| Performance/Balance | `2` |
| Turbo | `3` |
| Manual | `4` |
| DC Manual | `9` |

The XTU proposal cache exists only for `0`, `1`, `2`, `3`, `4`, and `9`.

Fallback:

```text
if requested == MANUAL and SupportManualMode == false:
    effective = TURBO

if requested == DC_MANUAL and SupportDCManualMode == false:
    effective = PERFORMANCE
```

### 3. Intel Profile Fields

| Field | Type | Manual bounds |
| --- | --- | --- |
| `Cache Voltage Mode` | option | index |
| `Cache Voltage` | number | upper |
| `Cache Voltage Offset` | number | upper |
| `Cache IccMax` | number | upper |
| `Processor Cache Ratio` | number | upper |
| `Core Voltage Mode` | option | index |
| `Core Voltage` | number | upper |
| `Core Voltage Offset` | number | upper |
| `Processor Core IccMax` | number | upper |
| `Activit Core 1..10` | number | upper |
| `Turbo Boost Power Max` | number | upper |
| `Turbo Boost Short Power Max` | number | upper |
| `Turbo Boost Power Time` | number | upper |
| `PL1` | number | lower + upper |
| `PL2` | number | lower + upper |
| `BIOS Per-Core 0..7` | number | lower + upper |

`Activit` is the exact name in Armoury-compatible configuration.

Additional flags:

```text
IsEnabled
SupportManualMode
SupportDCManualMode
SupportXMP
SupportVCoreOffset
SupportDynamicCore
```

A missing value in internal Armoury records is represented by
`-9999`. In a new API, it should be an optional value.

### 4. Laptop/desktop routing

#### 4.1. Notebook

```text
Turbo Boost Power Max       -> XTU field disabled
Turbo Boost Short Power Max -> XTU field disabled
Turbo Boost Power Time      -> XTU field disabled

PL1/PL2:
    Silent      disabled
    Performance disabled
    Turbo       disabled
    Manual      available through ASUS WMI
    DC Manual   available through ASUS WMI

all fields except PL1/PL2:
    DC Manual disabled
```

#### 4.2. Desktop

```text
PL1                   disabled
PL2                   disabled
BIOS Per-Core 0..7    disabled
all DC Manual fields  disabled
```

Desktop turbo power settings use XTU controls `0x30`, `0x2F`,
and `0x42`. Notebook PL1/PL2 use ASUS WMI `0x001200A3/0x001200A0`.

### 5. Voltage mode

| Option index | Mode |
| ---: | --- |
| `0` | Adaptive |
| `1` | Static |

Runtime uses the option's position in the list. The internal static-object field
is incorrectly `0` for both variants and must not be used to
encode `Static`.

### 6. Selecting a Mode-Specific Value

```text
function profile_value(item_name, mode):
    if not cpu.IsEnabled:
        return NONE
    if mode not in {SILENT, PERFORMANCE, TURBO, MANUAL, DC_MANUAL}:
        return NONE

    item = find exact item_name
    if item is NONE or not item.IsEnabled:
        return NONE

    if mode == MANUAL and not cpu.SupportManualMode:
        return NONE

    if mode == DC_MANUAL:
        if not cpu.SupportDCManualMode:
            return NONE
        if not item.IsDCManualEnabled:
            return NONE

    if item.type == OPTION:
        return item.<mode>Index
    else:
        return item.<mode>
```

Manual bounds are selected as follows:

```text
NUMBER -> LowerLimit/UpperLimit
OPTION -> ManualIndex
```

For DC Manual:

```text
NUMBER -> DCLowerLimit/DCUpperLimit
OPTION -> DCManualIndex
```

Armoury XML does not serialize `DCManualIndex` for an option, although the model
field exists. Importing such a profile must not treat the absent index
as zero without an explicit default.

### 7. Intel XTU control IDs

| Profile field | Control ID |
| --- | ---: |
| `Activit Core 1` | `0x1D` |
| `Activit Core 2` | `0x1E` |
| `Activit Core 3` | `0x1F` |
| `Activit Core 4` | `0x20` |
| `Activit Core 5` | `0x2A` |
| `Activit Core 6` | `0x2B` |
| `Activit Core 7` | `0x60` |
| `Activit Core 8` | `0x61` |
| `Activit Core 9` | `0x6B` |
| `Activit Core 10` | `0x6C` |
| `Processor Cache Ratio` | `0x4C` |
| `Cache IccMax` | `0x6A` |
| `Processor Core IccMax` | `0x66` |
| `Turbo Boost Power Max` | `0x30` |
| `Turbo Boost Short Power Max` | `0x2F` |
| `Turbo Boost Power Time` | `0x42` |
| `Cache Voltage Mode` | `0x4E` |
| `Core Voltage Mode` | `0x58` |
| `Cache Voltage` | `0x4D` |
| `Core Voltage` | `0x02` |
| `Cache Voltage Offset` | `0x4F` |
| `Core Voltage Offset` | `0x22` |
| XMP profile status | `0x40` |

PL1, PL2, and BIOS Per-Core are not added to the XTU proposal.

### 8. XTU lifecycle

Windows backend:

```text
initialize IntelOverclockingLibrary
require InitializeCheck()

obtain TuningLib lazily
initialize TuningLib
require TuningLib.InitializeCheck()
```

Service:

```text
service name = XTU3SERVICE
poll interval = 5 seconds
```

Armoury starts the service if it is stopped. If the service-process PID changes,
the SDK is recreated completely. The first consumer starts the monitoring task;
the last releases the tuning, monitoring, and system-info interfaces.

### 9. XTU capability model

For each ID:

```text
control = tuning.GetControl(id)

if control is NONE:
    capability.supported = false
else:
    capability = {
        supported: true,
        default: control.DefaultValue,
        active: control.ActiveValue,
        boot: control.BootValue,
        supported_values: control.SupportedValues
    }
```

If `SupportedValues` is nonempty, the range is built from its actual minimum and
maximum. An empty list does not mean the range is `0..0`: the control remains
supported, but its permitted range is unknown.

The Armoury helper incorrectly initializes its bounds search with `min=100`
and `max=8`; these constants are not XTU protocol limits.

### 10. Default Proposal for Windows Mode

Proposal `0` is built when loading Performance/Balance `2`.

For `Activit Core 1..10`:

```text
default = control.DefaultValue

if 29 <= uint(default) <= 100:
    proposal_value = default
else:
    proposal_value = configured_profile_value
```

For the remaining XTU controls, `control.DefaultValue` is used.

A control is included only if:

```text
profile field is not -9999
GetControl(id) succeeded
```

### 11. Profile proposal

```text
function build_xtu_proposal(mode, profile):
    require mode in {0, 1, 2, 3, 4, 9}

    if mode == PERFORMANCE:
        cached[WINDOWS] = build_default_proposal(profile)

    proposal = []

    for mapping in XTU_CONTROL_TABLE:
        value = profile_value(mapping.field, mode)
        if value is NONE:
            continue

        capability = xtu_capability[mapping.id]
        require capability.supported
        validate value against capability.supported_values

        proposal.append({
            id: mapping.id,
            value: decimal(value)
        })

    cached[mode] = proposal
```

The Armoury profile builder does not call `GetControl` before adding an entry
and delegates ID validation to `Tune`. Probing before construction allows
an error to identify the specific field.

### 12. Applying an XTU Proposal

```text
function apply_xtu_proposal(mode):
    require mode in {0, 1, 2, 3, 4, 9}
    require cached[mode] is not empty

    tune_ok, requires_reboot =
        tuning.Tune(cached[mode])

    require tune_ok

    apply_ok =
        tuning.ApplyChanges(requires_reboot)

    require apply_ok

    return {
        applied: true,
        requires_reboot
    }
```

Armoury returns `tune_ok` and ignores the `ApplyChanges` result in the
multi-control path. These two results must be checked separately.

The Armoury single-control path performs:

```text
Tune(id, value)
ApplyChanges(requires_reboot)
Restart()
```

Here, `Restart()` is an Intel SDK method, not an OS reboot.

### 13. XTU readback

For each submitted control:

```text
active = tuning.GetControl(id).ActiveValue
compare active with requested value in the control's native numeric type
```

Armoury allows up to five shared retries at `1000 ms` intervals,
but uses one retry counter for all controls. Retries stop
after the first mismatch.

Armoury casts `double` values to integers before comparison. An implementation
should compare decimal/double values without dropping the fractional part and
with a tolerance matching the specific control's step.

Result:

```text
control_id -> {
    requested,
    active,
    matched
}
```

### 14. XTU Boot Probes and XMP

#### 14.1. OC boot probe

Armoury reads `BootValue` from control `0x50`.

```text
if BootValue(0x50) == 0
   and any of Activit Core 1..9 is configured:
    mark Intel OC unsupported
```

The tenth `Activit Core` does not check this condition.

#### 14.2. XMP support

XMP is considered supported if:

```text
GetXmpProfiles() exists
profiles.count > 0
profiles[0] exists
any proposal in profiles[0] has Value != 0
```

Current status:

```text
control = GetAvailableControls().find(id == 0x40)
xmp_active = uint(control.BootValue) == 2
```

The examined wrapper has no XMP setter.

### 15. XTU system information

| Value | Source | Fallback |
| --- | --- | ---: |
| Physical CPU cores | `SystemInfoLib.Processor.GetPhysicalCpuCoreCount()` | `1` |
| Maximum memory frequency | Monitor ID `0x00000011` | `2800` |
| Maximum processor core voltage | Monitor ID `0xA5000004` | `3.0` |

Monitor maxima can only increase the initial fallback.

### 16. Notebook PL1/PL2

#### 16.1. Device IDs

| Field | Device ID |
| --- | ---: |
| PL1 / STAPM | `0x001200A3` |
| PL2 / PPT | `0x001200A0` |

The profile integer is passed as a raw `u32` without multiplication or division.
The WMI contract does not declare a physical unit.

#### 16.2. Capability

Request:

```text
44 53 54 53 04 00 00 00 <device_id:u32-le>
```

PL1 example:

```text
44 53 54 53 04 00 00 00 A3 00 12 00
```

Response:

```text
require at least 4 bytes
raw = u32 little-endian
reject 0xFFFFFFFE and other error sentinels
require (raw & 0x00010000) != 0
```

The low 16 bits are unused. This request reports support only; it does not
return current, minimum, maximum, default, or step.

#### 16.3. Write

Request:

```text
44 45 56 53 08 00 00 00 <device_id:u32-le> <value:u32-le>
```

Examples:

```text
PL1 raw 100:
44 45 56 53 08 00 00 00 A3 00 12 00 64 00 00 00

PL2 raw 135:
44 45 56 53 08 00 00 00 A0 00 12 00 87 00 00 00
```

Algorithm:

```text
function write_notebook_power_limit(device_id, raw_value):
    require device_id in {0x001200A3, 0x001200A0}

    capability = DSTS(device_id)
    reject error sentinel
    require validity bit 16

    response = DEVS(device_id, raw_value)
    require transport success

    return ACCEPTED_WITHOUT_DEFINED_FIRMWARE_ACK
```

Armoury does not compare the response with `1`. Repeating `DSTS` repeats the
capability probe and is not readback.

#### 16.4. Ranges

`LowerLimit`, `UpperLimit`, and defaults come from model-specific profile data,
not from firmware.

One platform fixture:

| Field | Min | Default | Max | Step |
| --- | ---: | ---: | ---: | ---: |
| PL1 | `28` | `100` | `110` | `1` raw |
| PL2 | `28` | `135` | `135` | `1` raw |

These values must not be applied to another model. If a verified platform
table is absent, the described `DSTS` provides no data for a safe setter.

### 17. Firmware VCoreOffset

#### 17.1. Difference from XTU

| Parameter | Backend |
| --- | --- |
| `Core Voltage Offset` | XTU `0x22` |
| `VCoreOffset` | ASUS `0x00120077/0x00120076` |

#### 17.2. Limit probe

```text
DSTS(0x00120077)
```

Request:

```text
44 53 54 53 04 00 00 00 77 00 12 00
```

Parsing:

```text
reject transport failure
reject error sentinels
require validity bit 16

first_limit  = (raw & 0xFF) * 0.01
second_limit = ((raw >> 8) & 0xFF) * 0.01
```

Armoury clamps the saved value:

```text
if cached_offset + first_limit > second_limit:
    cached_offset = second_limit - first_limit
```

The meanings of the two bytes and offset polarity are not defined by the firmware contract.

Runtime capability:

```text
vcore_supported =
    cpu.IsEnabled
    and cpu.SupportManualMode
    and cpu.SupportVCoreOffset
    and DSTS(0x00120077) passed transport,
        sentinel and validity checks
```

#### 17.3. Encoding

```text
step = trunc(offset / 0.01)
encoded = 2 * step
```

Argument:

| Bits | Meaning |
| --- | --- |
| `0..7` | Unsigned encoded magnitude |
| `8` | Enable |
| `9..31` | `0` |

```text
argument = encoded
if enabled:
    argument |= 0x100
```

Firmware code quantum:

```text
offset_numeric = encoded * 0.005
```

The Armoury encoder produces only even codes, so the input step is
`0.01`. The mathematical non-wrapping input range is `0.00..1.27`; the safe
range is defined by platform data, not by byte width.

Before encoding:

```text
require offset >= 0
require offset <= 1.27
require offset is aligned to 0.01
require offset + first_limit <= second_limit
require 2 * trunc(offset / 0.01) <= 255
```

#### 17.4. Write

```text
response = DEVS(0x00120076, argument)
require transport success
require response == 1
```

Examples:

```text
enable magnitude 0.05:
44 45 56 53 08 00 00 00 76 00 12 00 0A 01 00 00

disable:
44 45 56 53 08 00 00 00 76 00 12 00 00 00 00 00
```

`DSTS 0x00120077` returns limits, not the current value. Readback is absent.

#### 17.5. Saved value

Armoury cache:

```text
HKLM\SOFTWARE\ASUS\ARMOURY CRATE Service\ThrottlePlugin\ROG ATKStatus
    VCoreOffset : REG_DWORD
```

```text
stored = int32(offset * 1000.0)
offset = int32(stored) * 0.001
```

This cache is not firmware state.

### 18. Intel Profile Application Order

```text
function apply_intel_profile(requested_mode, profile):
    mode = resolve_manual_fallback(requested_mode)

    vcore_written_before_xtu = false

    desired_vcore =
        profile.VCoreOffset
        if vcore_supported
           and mode == MANUAL
           and profile.VCoreOffset is present
        else NONE

    if desired_vcore is present
       and desired_vcore > last_successful_vcore:
        require write_vcore(desired_vcore, enabled=true)
        last_successful_vcore = desired_vcore
        vcore_written_before_xtu = true

    proposal = build_xtu_proposal(mode, profile)
    if proposal is not empty:
        xtu_result = apply_xtu_proposal(mode)

    if desired_vcore is present
       and not vcore_written_before_xtu
       and desired_vcore <= last_successful_vcore:
        require write_vcore(desired_vcore, enabled=true)
        last_successful_vcore = desired_vcore

    if vcore_supported and mode != MANUAL:
        require write_vcore(0, enabled=false)
        last_successful_vcore = 0

    if mode == MANUAL or mode == DC_MANUAL:
        if profile.PL1 is present:
            write_notebook_power_limit(0x001200A3, profile.PL1)
        if profile.PL2 is present:
            write_notebook_power_limit(0x001200A0, profile.PL2)

    apply BIOS per-core settings from module 6

    return status of every backend separately
```

`last_successful_vcore` is updated only after response `1`.

### 19. Unresolved Values

| Field or operation | Unresolved part |
| --- | --- |
| XTU controls | Linux-equivalent backend and correspondence of its units to the Intel SDK |
| XTU `0x50` | Complete semantics of the boot control |
| XMP | Setter is absent |
| PL1/PL2 raw integer | Physical unit |
| PL1/PL2 capability response | Range/default/current are not returned |
| PL1/PL2 `DEVS` response | Command-specific acknowledgement is not checked |
| `0x00120077` byte 0/1 | Exact names of the two limits |
| VCoreOffset | Polarity and physical unit of the magnitude |
| VCoreOffset current state | Getter/readback is absent |

---

## Module 8. AMD CPU Tuning

### 1. Backends

| Platform | Backend |
| --- | --- |
| Desktop, `ProductLine == 2` | AMD Ryzen SDK |
| Notebook, `ProductLine == 1` or `8` | ASUS WMI power controls |
| Mobile telemetry | AMD platform library without OC setters |
| Temperature protection | Userspace worker over AMD telemetry and the OC setter |

The same names, `PPT`, `EDC`, and `TDC`, use different transports and
different scaling on desktop and notebook systems.

### 2. AMD OC mode

| Index | Mode |
| ---: | --- |
| `0` | PBO |
| `1` | Manual |

This field is part of the AMD profile. It is distinct from the Armoury recipe
`Silent/Performance/Turbo/Manual/DC Manual`.

### 3. AMD Profile Fields

| Field | Type | Manual bounds |
| --- | --- | --- |
| `OC Mode` | option | index |
| `All Core Frequency` | number | lower + upper |
| `CPU Voltage` | number | none |
| `PPT Limit` | number | lower + upper |
| `EDC Limit` | number | lower + upper |
| `TDC Limit` | number | lower + upper |
| `STAPM` | number | lower + upper |
| `APU sPPT Limit` | number | lower + upper |
| `Platform sPPT` | number | lower + upper |
| `fPPT Limit` | number | lower + upper |

Support flags:

```text
IsEnabled
SupportSavesMode
SupportBalanceMode
SupportTurboMode
SupportManualMode
SupportDCManualMode
SupportThrottleControl
LowerBoundOfThrottleControl
UpperBoundOfThrottleControl
```

`CPU Voltage` receives no lower/upper bounds from the managed profile model.
The presence of a runtime field does not create a safe range.

### 4. Notebook/desktop routing

#### 4.1. Notebook

Disabled:

```text
OC Mode
All Core Frequency
CPU Voltage
EDC Limit
TDC Limit
```

The following firmware fields remain:

```text
PPT Limit
STAPM
APU sPPT Limit
Platform sPPT
fPPT Limit
```

A particular field is applied only if it is enabled in the platform profile.

#### 4.2. Desktop

Disabled:

```text
STAPM
APU sPPT Limit
Platform sPPT
fPPT Limit
DC Manual for all fields
```

The following Ryzen SDK fields remain:

```text
OC Mode
All Core Frequency
CPU Voltage
PPT Limit
EDC Limit
TDC Limit
```

### 5. Selecting a Value by Recipe

Before reading a field, its support flag is checked:

| Recipe | Required flag |
| --- | --- |
| Silent | `SupportSavesMode` |
| Performance | `SupportBalanceMode` |
| Turbo | `SupportTurboMode` |
| Manual | `SupportManualMode` |
| DC Manual | `SupportManualMode`, then `SupportDCManualMode` |

DC Manual additionally requires:

```text
item.IsDCManualEnabled == true
```

A missing value in the Armoury ABI is `-9999` or `-9999.0`. In a typed model,
it is represented as `None`.

### 6. Selecting a Desktop Ryzen Library

The Ryzen Master driver is located by a hardware ID containing:

```text
AMDRMDRIVER
```

The `DriverVersion` from its SetupAPI driver key is used.

Armoury table:

| Condition | Library |
| --- | --- |
| Driver version `0` | No versioned library is loaded |
| Model `FX505DY` or `FX705DY` | `AMDCPULibrary.dll` |
| Version `<= 1.3.0.0` | `AMDCPULibrary.dll` |
| `1.3.0.0 < version <= 1.5.0.0` | `AMDCPULibraryDT/AMDCPULibraryDT.dll` |
| `1.5.0.0 < version <= 1.6.0.0` | `AMDCPULibrary_1.6_DT/AMDCPULibrary_1.6_DT.dll` |
| `1.6.0.0 < version <= 1.9.0.0` | `AMDCPULibrary_1.9_DT/AMDCPULibrary_1.9_DT.dll` |
| Version `> 1.9.0.0` | `AMDCPULibrary_2.0_DT/AMDCPULibrary_2.0_DT.dll` |

Armoury compares versions as case-insensitive strings. When reproducing
this selection, version segments should be parsed numerically.

The mobile library exports:

```text
AMDSDK_Init
AMDSDK_Uninit
NumberOFPhysicalCPU
GetCPUStatus
GetMemoryFrequency
```

Desktop variants additionally export:

```text
SetOverclockSettings
SetOverclockSettingsEx
```

Successful initialization of the telemetry library does not imply OC support.

### 7. AMD SDK lifecycle

```text
function initialize_amd_sdk():
    lock global SDK state

    if reference_count > 0:
        reference_count += 1
        return success

    evaluate VBS/memory-integrity compatibility
    load signed Platform.dll from selected SDK directory
    resolve GetPlatform
    platform = GetPlatform()
    require platform.Initialize(0, 0)

    reference_count = 1
```

`AMDSDK_Uninit` releases the platform when the reference count transitions `1 -> 0`.

Return values from the first initialization:

| Return | Meaning |
| ---: | --- |
| `1` | Platform initialized |
| `-1` | SDK variant blocked by VBS/memory integrity |
| `-2` | Failed to load `Platform.dll` |
| `-3` | `GetPlatform` was not found or `platform.Initialize` failed |

If the library is already active, the incremented reference count is returned.

### 8. AMD telemetry

#### 8.1. Physical core count

`NumberOFPhysicalCPU` counts Windows topology entries with:

```text
Relationship == RelationProcessorCore
```

This is the number of physical cores, not CPU packages.

#### 8.2. `GetCPUStatus`

ABI:

```text
GetCPUStatus(physical_core_count, output_buffer)
```

```text
output_buffer[0] = record_count
```

Record `i`:

| Byte offset | Type | Value |
| ---: | --- | --- |
| `32*i + 4` | `i32` | Average/current frequency |
| `32*i + 12` | `i32` | Voltage multiplied by `1000` |
| `32*i + 34` | `i16` | Temperature |

Temperature is in the high word of the dword at offset `32*i + 32`.

Mobile aggregation:

```text
logical_count = logical processors in package 0

if physical_core_count <= 1:
    group_size = 1
    output_count = logical_count
else:
    group_size = logical_count / physical_core_count
    output_count = physical_core_count

for every logical processor:
    read current P-state
    read frequency
    read voltage for current P-state
    read temperature
    average each group of group_size processors
```

Desktop variants prefer aggregate PM-table voltage/temperature when
the SDK returned that data; otherwise they use the same per-logical path.

#### 8.3. Memory frequency

Source:

```text
ROOT\CIMV2
SELECT * FROM Win32_PhysicalMemory
ConfiguredClockSpeed
```

The Armoury wrapper also returns code `0` on error, so the caller must
separately check whether the output value was actually written.

### 9. Desktop setter ABI

```text
uint32 SetOverclockSettings(
    uint32 flags,
    uint32 all_core_frequency,
    double cpu_voltage,
    bool *reboot_required)
```

```text
uint32 SetOverclockSettingsEx(
    uint32 flags,
    uint32 all_core_frequency,
    double cpu_voltage,
    uint32 ppt,
    uint32 edc,
    uint32 tdc,
    bool *reboot_required)
```

The short form calls:

```text
SetOverclockSettingsEx(
    flags & 0x03,
    all_core_frequency,
    cpu_voltage,
    0,
    0,
    0,
    reboot_required)
```

### 10. Desktop flags

| Flag | Operation |
| ---: | --- |
| `0x01` | Set all-core frequency |
| `0x02` | Convert voltage to VID and set CPU VID |
| `0x10` | Set PPT |
| `0x20` | Set EDC |
| `0x40` | Set TDC |

```text
power_only =
    (flags & 0x03) == 0
    and (flags & 0x70) != 0
```

Construction:

```text
function build_desktop_amd_flags(profile):
    flags = 0

    if profile.oc_mode == MANUAL:
        if profile.all_core_frequency is present:
            flags |= 0x01
        if profile.cpu_voltage is present:
            flags |= 0x02

    if profile.oc_mode == PBO:
        if profile.ppt is present:
            flags |= 0x10
        if profile.edc is present:
            flags |= 0x20
        if profile.tdc is present:
            flags |= 0x40

    return flags
```

### 11. Desktop scaling

Before calling the library:

```text
sdk_frequency = profile.all_core_frequency * 100
sdk_voltage   = profile.cpu_voltage
sdk_ppt       = profile.ppt
sdk_edc       = profile.edc
sdk_tdc       = profile.tdc
```

Inside the AMD library:

```text
PPT argument to SDK virtual setter = sdk_ppt * 1000
EDC argument to SDK virtual setter = sdk_edc * 1000
TDC argument to SDK virtual setter = sdk_tdc * 1000
```

This scaling applies only to the Ryzen SDK. Notebook WMI sends the raw profile
integer without `*1000`.

### 12. `SetOverclockSettingsEx`

```text
function set_overclock_settings_ex(
    flags, frequency, voltage, ppt, edc, tdc):

    lock AMD SDK

    if SDK is not initialized:
        return 0xFFFFFFFF

    cpu = first CPU device in package 0
    if cpu is NONE:
        return 0xFFFFFFFE

    if CPUID family/type is unsupported:
        return 0xFFFFFFFD

    errors = 0
    power_only =
        (flags & 0x03) == 0
        and (flags & 0x70) != 0

    rc, oc_mode = cpu.GetCurrentOCMode()
    if rc != 0 and rc != 5:
        errors |= 0x000001

    if rc == 5:
        if cpu.GetPMTableData(pm_table) != 0:
            errors |= 0x000002
        oc_mode = pm_table.oc_mode

    if (oc_mode & 0x02) != 0
       and (flags & 0x03) == 0:
        if cpu.DisableOverclocking() != 0:
            errors |= 0x000004

        read OC mode again
        if fallback PM-table read fails:
            errors |= 0x000008

    if (oc_mode & 0x04) != 0
       or (oc_mode & 0x08) != 0:

        if (oc_mode & 0x08) != 0:
            rc = second_device.SetAutoOverclockingCPU(0)
            if rc == 0:
                errors |= 0x000010
            else:
                reboot_required = true

        if not power_only:
            read current/default PPT
            restore PPT
            read current/default EDC
            restore EDC
            read current/default TDC
            restore TDC

    if (flags & 0x10) != 0:
        set requested PPT * 1000

    if (flags & 0x20) != 0:
        set requested EDC * 1000

    if (flags & 0x40) != 0:
        set requested TDC * 1000

    if power_only:
        return errors

    if (flags & 0x03) == 0:
        return errors

    if (oc_mode & 0x02) == 0:
        if cpu.EnableOverclocking() != 0:
            errors |= 0x100000

    if (flags & 0x02) != 0:
        rc, vid = cpu.GetVIDbyVoltage(voltage)
        if rc != 0:
            errors |= 0x200000
        else if cpu.SetOverclockCPUVID(vid, 0) != 0:
            errors |= 0x400000

    if (flags & 0x01) != 0:
        if cpu.SetOverclockFreqAllCores(frequency) != 0:
            errors |= 0x800000

    return errors
```

The setter is not transactional. A successful earlier operation remains applied
even if a later operation sets an error bit.

### 13. Desktop error mask

| Bit | Operation |
| ---: | --- |
| `0x000001` | `GetCurrentOCMode` |
| `0x000002` | Initial `GetPMTableData` fallback |
| `0x000004` | `DisableOverclocking` |
| `0x000008` | Repeat `GetPMTableData` |
| `0x000010` | `SetAutoOverclockingCPU(0)` returned zero |
| `0x000020` | Get current/default PPT |
| `0x000040` | Restore PPT |
| `0x000080` | Get current/default EDC |
| `0x000100` | Restore EDC |
| `0x000200` | Get current/default TDC |
| `0x000400` | Restore TDC |
| `0x010000` | Apply requested PPT |
| `0x020000` | Apply requested EDC |
| `0x040000` | Apply requested TDC |
| `0x100000` | `EnableOverclocking` |
| `0x200000` | `GetVIDbyVoltage` |
| `0x400000` | `SetOverclockCPUVID` |
| `0x800000` | `SetOverclockFreqAllCores` |

```text
0x00000000 -> no flagged errors
0xFFFFFFFF -> SDK not initialized
0xFFFFFFFE -> CPU device not found
0xFFFFFFFD -> unsupported CPU family/type
```

Return code `5` from the OC-mode getter switches the read to the PM table and
does not set an error bit by itself.

### 14. Reboot flag

| Library | Writes `*reboot_required` |
| --- | --- |
| `AMDCPULibraryDT` | no |
| `AMDCPULibrary_1.6_DT` | no |
| `AMDCPULibrary_1.9_DT` | no |
| `AMDCPULibrary_2.0_DT` | yes |

The flag becomes true after the
`SetAutoOverclockingCPU(0)` branch when its return is nonzero. In library `2.0`,
it is written on normal exit and on three early error exits.

For older libraries, output must be initialized to `false` before the call;
the absence of a write cannot be interpreted as a confirmed value.

### 15. Temperature throttle

#### 15.1. Start Conditions

```text
CPU vendor == AMD
SupportThrottleControl == true
UpperBoundOfThrottleControl > LowerBoundOfThrottleControl
NumberOFPhysicalCPU export exists
GetCPUStatus export exists
SetOverclockSettings export exists
NumberOFPhysicalCPU() > 0
```

The mobile library does not export `SetOverclockSettings` and therefore
does not support this worker.

Period:

```text
1000 ms
```

#### 15.2. Transitions

The worker runs only when:

```text
profile.oc_mode == MANUAL
all_core_frequency or cpu_voltage is present
```

Restore flags:

```text
if all_core_frequency is present: flags |= 0x01
if cpu_voltage is present:        flags |= 0x02
```

Algorithm:

```text
function throttle_tick(profile, state):
    if profile.oc_mode != MANUAL:
        return

    restore_flags = flags for configured frequency/voltage
    if restore_flags == 0:
        return

    status = GetCPUStatus(physical_core_count)
    require status call succeeded
    require status.record_count > 0

    average_temperature =
        sum(status[i].temperature)
        / status.record_count

    lock throttle state
    try:
        if state.active:
            if average_temperature <= lower_bound:
                rc = SetOverclockSettings(
                    restore_flags,
                    profile.all_core_frequency * 100,
                    profile.cpu_voltage,
                    &reboot_required)

                if rc == 0:
                    state.active = false
                else:
                    state.error = rc

        else:
            if average_temperature >= upper_bound:
                rc = SetOverclockSettings(
                    0,
                    0,
                    0.0,
                    &reboot_required)

                if rc == 0:
                    state.active = true
                else:
                    state.error = rc
    finally:
        unlock
```

Hysteresis:

```text
temperature >= upper -> disable manual frequency/voltage OC
temperature <= lower -> restore manual frequency/voltage OC
```

Armoury changes `state.active` before checking the setter result. The algorithm
shown here commits the transition only after return `0`, so a failed enter/leave
is retried on the next tick.

#### 15.3. Normal Apply During Throttle

If throttle is active:

```text
effective_flags = profile_flags & 0xFFFFFFF0
```

Frequency/voltage bits are removed; power-limit bits are retained.

If the new profile contains neither `0x01` nor `0x02`, the throttle state is reset.

When stopping the worker, Armoury calls
`SetOverclockSettings(0, 0, 0.0, ...)` if the current profile uses AMD
Manual OC. This disables manual frequency/voltage state; the profile is not
restored automatically after the worker stops.

### 16. Notebook ASUS WMI power controls

#### 16.1. Device IDs

| Profile field | Device ID |
| --- | ---: |
| `PPT Limit` | `0x001200A0` |
| `EDC Limit` | `0x001200A1` |
| `TDC Limit` | `0x001200A2` |
| `STAPM` | `0x001200A3` |
| `APU sPPT Limit` | `0x001200B0` |
| `Platform sPPT` | `0x001200B1` |
| `fPPT Limit` | `0x001200C1` |

For all IDs, the wire value is a raw `u32` passed without scaling. The
contract does not declare a physical unit.

#### 16.2. Capability

```text
function probe_notebook_amd_field(device_id):
    raw = DSTS(device_id)
    reject transport failure
    reject known DSTS error sentinels
    require (raw & 0x00010000) != 0
    return supported
```

The low bits provide no current/minimum/maximum/default/step values.

#### 16.3. Packets

Capability:

```text
44 53 54 53 04 00 00 00 <device_id:u32-le>
```

Write:

```text
44 45 56 53 08 00 00 00 <device_id:u32-le> <value:u32-le>
```

Write:

```text
function write_notebook_amd_field(field, value):
    id = AMD_WMI_ID[field]
    require probe_notebook_amd_field(id)
    require value fits u32
    validate value against verified platform bounds

    response = DEVS(id, value)
    require transport success

    return ACCEPTED_WITHOUT_DEFINED_FIRMWARE_ACK
```

Armoury does not compare the response with `1`. Repeating `DSTS` remains a
capability probe and is not readback.

#### 16.4. Ranges and Units

Bounds and defaults come from model-specific profile configuration.
No firmware range query exists in the identified path.

Desktop scaling must not be applied to notebooks:

```text
desktop Ryzen SDK EDC/TDC/PPT -> profile integer * 1000
notebook ASUS WMI             -> profile integer as raw u32
```

Even if the profile labels EDC/TDC as current, the WMI contract itself does not
confirm the physical unit.

### 17. Complete Backend Selection

```text
function apply_amd_profile(recipe, platform, profile):
    require CPU vendor == AMD
    require profile is enabled for recipe

    if platform.ProductLine == 2:
        require SetOverclockSettingsEx export

        flags = build_desktop_amd_flags(profile)

        if throttle_state.active:
            flags &= 0xFFFFFFF0

        result = SetOverclockSettingsEx(
            flags,
            profile.all_core_frequency * 100,
            profile.cpu_voltage,
            profile.ppt,
            profile.edc,
            profile.tdc,
            &reboot_required)

        decode normal bitmask or special return
        return structured result

    if platform.ProductLine in {1, 8}
       and recipe in {MANUAL, DC_MANUAL}:

        results = {}
        for field in NOTEBOOK_AMD_WMI_FIELDS:
            if field is enabled
               and profile[field] is present:
                results[field] =
                    write_notebook_amd_field(
                        field,
                        profile[field])

        return results

    return UNSUPPORTED
```

Desktop and notebook branches are mutually exclusive based on `ProductLine`.

### 18. Unresolved Values

| Field or operation | Unresolved part |
| --- | --- |
| Desktop `CPU Voltage` | Safe bounds are absent from the managed profile |
| Ryzen SDK virtual setters | Linux-equivalent backend |
| Old desktop libraries | Reliable `reboot_required` output |
| Mobile library | OC setters are absent |
| Notebook WMI power fields | Physical units |
| Notebook WMI capability | Range/default/current/step |
| Notebook WMI `DEVS` | Command-specific acknowledgement |
| Notebook WMI power state | Readback is absent |
| ProductLine | Value comes from configuration and is not discovered by this CPU path |

---

## Module 9. GPU Tuning

### 1. Vendor types

| Value | Vendor |
| ---: | --- |
| `0` | Unknown |
| `1` | NVIDIA |
| `2` | AMD |
| `3` | Intel |
| `4` | Qualcomm |

If `Vendor` is absent from Armoury XML, NVIDIA is selected.

Editable tuning schema in the examined profile path:

| Vendor | Tuning fields | Fan points |
| --- | --- | ---: |
| NVIDIA | Full set | `10` |
| AMD | No `OverclockItem` | `5` |
| Intel | No `OverclockItem` | `10` |
| Qualcomm | No `OverclockItem` | `0` |

The absence of `OverclockItem` does not imply the absence of telemetry or other
vendor functions.

### 2. NVIDIA profile fields

| Field | Manual bounds |
| --- | --- |
| `GPU Processor Clock Offset` | lower + upper |
| `GPU Memory Clock Offset` | lower + upper |
| `Power Target` | none |
| `Thermal Target` | none |
| `Dynamic Boost` | lower + upper |
| `NB Thermal Target` | lower + upper |

`Mode 2` is stored separately as an ordered TGP level list:

```text
Default = 0
Level1
Level2
...
```

The Armoury native limit record reserves at most `10` Mode 2 levels.

### 3. Desktop/notebook availability

Notebook:

```text
Power Target      unsupported
Thermal Target    unsupported
Dynamic Boost     unavailable in DC Manual
Mode 2            unavailable in DC Manual
processor offset  permitted by profile flags
memory offset     permitted by profile flags
NB thermal target permitted by profile flags
```

Desktop:

```text
Dynamic Boost     unsupported
NB Thermal Target unsupported
Mode 2            unsupported
Power Target      unavailable in DC Manual
Thermal Target    unavailable in DC Manual
processor offset  permitted by profile flags
memory offset     permitted by profile flags
```

The effective capability additionally requires a runtime vendor/firmware probe.

### 4. SLI/Non-SLI selection

Separate sets exist for:

```text
overclock items
manual limits
fan curves
NVIDIA driver settings
Whisper
TGP Mode 2
```

```text
if SupportSLI and ForSLI:
    use ForSLI records
else:
    use NonSLI records
```

When `SupportSLI == false`, the Non-SLI branch is used.

### 5. NVIDIA driver settings

#### 5.1. Power management mode

```text
Setting ID = 0x1057EB71
```

| Raw value | Mode |
| ---: | --- |
| `5` | Optimal power |
| `0` | Adaptive |
| `1` | Prefer maximum performance |
| `2` | NVIDIA driver-controlled |
| `3` | Prefer consistent performance |

#### 5.2. Texture filtering quality

```text
Setting ID = 0x00CE2691
```

| Raw value | Mode |
| ---: | --- |
| `0x00000000` | Quality |
| `0xFFFFFFF6` | High quality |
| `0x0000000A` | Performance |
| `0x00000014` | High performance |

Each setting stores:

```text
Windows
Silent
Performance
Turbo
Manual
DC Manual
```

The Armoury importer converts an unknown raw value to option `0`. In an
independent importer, an unknown value should be retained as raw instead of replaced.

### 6. GPU tuning request

The request occupies `36` bytes:

| Offset | Type | Field |
| ---: | --- | --- |
| `0x00` | `u32` | `Size = 36` |
| `0x04` | `u32` | `Values` mask |
| `0x08` | `i32` | Processor clock offset |
| `0x0C` | `i32` | Memory clock offset |
| `0x10` | `i32` | Power target |
| `0x14` | `i32` | Thermal target |
| `0x18` | `i32` | Dynamic Boost |
| `0x1C` | `i32` | NB thermal target |
| `0x20` | `i32` | Mode 2 |

Mask:

| Bit | Field |
| ---: | --- |
| `0x01` | Desktop/ProductLine marker |
| `0x02` | Processor offset |
| `0x04` | Memory offset |
| `0x08` | Power target |
| `0x10` | Thermal target |
| `0x20` | Dynamic Boost |
| `0x40` | NB thermal target |
| `0x80` | Mode 2 |

A missing profile value is represented by `INT32_MIN`:

```text
-2147483648
```

A typed implementation uses optional fields and constructs the mask only from
present values.

### 7. Capability resolution

Capability has three independent sources:

```text
profile_supported
vendor_supported
firmware_supported
```

Primary NVIDIA fields:

| Field | Required runtime source |
| --- | --- |
| Processor offset | NVIDIA vendor control/range |
| Memory offset | NVIDIA vendor control/range |
| Power target | NVIDIA vendor control/range |
| Thermal target | NVIDIA vendor control/range |

ASUS fields:

| Field | Required runtime source |
| --- | --- |
| Dynamic Boost | `DSTS 0x001200C0` |
| NB thermal target | `DSTS 0x001200C2` |
| Mode 2 | `DSTS 0x00120098` |
| cTGP base watt | `DSTS 0x00120099` |

```text
field_available =
    profile_supported
    and matching runtime backend is supported
```

The presence of a value in XML does not create a capability by itself.

### 8. NVIDIA vendor request

The first request contains:

```text
Values = 0

if ProductLine == 2:       Values |= 0x01
if processor supported:    Values |= 0x02
if memory supported:       Values |= 0x04
if power supported:        Values |= 0x08
if thermal supported:      Values |= 0x10
```

```text
request.processor = selected profile processor offset
request.memory    = selected profile memory offset
request.power     = selected profile power target
request.thermal   = selected profile thermal target
```

Before sending:

```text
adapter vendor == NVIDIA
request.Size == 36
every mask bit has a validated value
every value is inside vendor-provided range
```

After the setter, the vendor current-value getter is called and all submitted
fields are compared.

Reset path:

```text
defaults = vendor get-default-values
build mask for fields being reset
set defaults
read current values
```

### 9. NVIDIA vendor units

#### 9.1. Processor and Memory Offsets

Both offsets are placed in one NVAPI performance-level structure and
sent in one vendor call.

The offset unit comes from the corresponding NVAPI control/range. ASUS WMI
does not participate in this operation.

#### 9.2. Power target

```text
nvapi_value = requested_percent * 1000
```

Two versions are used depending on the internal NVAPI interface version
structure. Threshold:

```text
40000 decimal = 0x9C40
```

#### 9.3. Thermal target

```text
nvapi_value = round(requested_degrees * 256)
```

#### 9.4. Retry

For a temporary NVAPI error:

```text
-220
```

Power and thermal operations:

```text
maximum attempts = 3
delay = 800 ms
stop after first success
```

The combined processor/memory setter in Armoury performs three vendor calls even
after success. An implementation stops retrying after an accepted write and
successful readback.

### 10. ASUS firmware GPU controls

#### 10.1. Device IDs

| Field | Read | Write | Device ID |
| --- | --- | --- | ---: |
| Dynamic Boost | `DSTS` | `DEVS` | `0x001200C0` |
| NB thermal target | `DSTS` | `DEVS` | `0x001200C2` |
| Mode 2 | `DSTS` | `DEVS` | `0x00120098` |
| cTGP base watt | `DSTS` | none | `0x00120099` |

#### 10.2. Capability packet

```text
44 53 54 53 04 00 00 00 <device_id:u32-le>
```

Device ID bytes:

| Field | Bytes |
| --- | --- |
| Dynamic Boost | `C0 00 12 00` |
| NB thermal target | `C2 00 12 00` |
| Mode 2 | `98 00 12 00` |
| cTGP base watt | `99 00 12 00` |

Validation:

```text
function probe_asus_gpu_field(device_id):
    raw = DSTS(device_id)
    reject transport failure
    reject known DSTS error sentinels
    require (raw & 0x00010000) != 0
    return raw
```

For write fields, the low bits are not interpreted as a current value.

#### 10.3. cTGP base watt

```text
raw = probe_asus_gpu_field(0x00120099)
cTGP_base_watt = raw & 0xFF
```

This is a read-only query. `0x00120099` is not a Mode 2 setter.

#### 10.4. Write packet

```text
44 45 56 53 08 00 00 00
<device_id:u32-le>
<raw_requested_value:u32-le>
```

There is no scaling:

```text
DEVS(0x001200C0, profile.dynamic_boost)
DEVS(0x001200C2, profile.nb_thermal_target)
DEVS(0x00120098, profile.mode2)
```

Armoury checks only the transport result. The response is not compared with
`1`; the subsequent `DSTS` is not used as readback.

### 11. ASUS GPU apply

The second 36-byte request contains only ASUS fields:

```text
Values = 0

if ProductLine == 2:
    Values |= 0x01

if dynamic_boost available:
    Values |= 0x20

if nb_thermal available:
    Values |= 0x40

if mode2 available:
    Values |= 0x80
```

```text
function apply_asus_gpu_fields(profile, capabilities):
    results = {}

    if capabilities.dynamic_boost:
        results.dynamic_boost =
            write_raw_asus_gpu(
                0x001200C0,
                profile.dynamic_boost)

    if capabilities.nb_thermal:
        results.nb_thermal =
            write_raw_asus_gpu(
                0x001200C2,
                profile.nb_thermal_target)

    if capabilities.mode2:
        require profile.mode2 is one of configured Mode 2 levels
        results.mode2 =
            write_raw_asus_gpu(
                0x00120098,
                profile.mode2)

    return results
```

`write_raw_asus_gpu`:

```text
probe DSTS for the exact ID
validate raw value against verified platform bounds/level list
send scalar DEVS
require transport success
return ACCEPTED_WITHOUT_DEFINED_FIRMWARE_ACK
```

### 12. Mode 2

Mode 2 consists of:

```text
ordered level list from platform configuration
selected raw level
read-only cTGP base watt from 0x00120099
write command 0x00120098
```

Mode 2 is not a normal continuous `OverclockItem`.

```text
Mode2Capability {
    supported
    levels[1..10]
    selected_level?
    ctgp_base_watt?
    write_acknowledged = false
}
```

In the identified Armoury path, the AC manual-limit getter attempts to obtain
Mode 2 as a normal overclock field and receives default limits. Writes are
validated against the ordered level list, not those default lower/upper values.

### 13. AMD and Intel GPU Branches

The legacy direct GPU API has:

```text
backend 1 = NVIDIA
backend 2 = AMD
```

The AMD branch passes processor/memory/power/thermal to the ADL helper. A
separate Radeon helper provides:

```text
adapter enumeration
performance status
temperature
fan status
GPU state
fan-curve setter
```

In the supplied `ThrottlePlugin`/`GPUControlLibrary` pair, the new tuning
operations are implemented on the NVIDIA adapter, but the corresponding AMD
adapter operations are absent. A per-method capability is required before each
call; vendor enum `AMD` is insufficient.

Intel and Qualcomm have no editable tuning fields in this schema.

### 14. Whisper

GPU Whisper uses a separate vendor operation:

```text
set_gpu_whisper(enable, spl_limit, min_fps)
```

Its platform switch, Dynamic Minimum FPS, bounds, and lifecycle are described
in Module 6. It is not part of the 36-byte tuning request.

### 15. Importing Armoury Configuration

For an NVIDIA setting, Whisper record, and TGP record, matching uses
two conditions:

```text
element type/name matches
record key/ID matches
```

The examined Armoury implementation uses `OR` instead of `AND`, allowing the
first matching child to be applied to multiple schema records.
An Armoury-compatible importer should use:

```text
element_name == expected
and record_key == expected
```

For Mode 2:

```text
require returned level list is not null
require level count > 0
require level count <= 10
```

### 16. Complete Algorithm

```text
function initialize_gpu_tuning(platform, profile):
    adapters = enumerate vendor adapters
    selected = select internal or external adapter

    vendor_capability =
        query selected adapter controls and ranges

    firmware_capability = {
        dynamic_boost:
            probe DSTS 0x001200C0,
        nb_thermal_target:
            probe DSTS 0x001200C2,
        mode2:
            probe DSTS 0x00120098,
        ctgp_base_watt:
            valid low byte from DSTS 0x00120099
    }

    profile_capability =
        select SLI/Non-SLI records
        and recipe-specific optional fields

    expose each field only when its profile and
    matching runtime backend capabilities agree
```

```text
function apply_gpu_profile(recipe):
    profile = resolve recipe and SLI branch

    vendor_request =
        processor/memory/power/thermal fields

    validate vendor values against vendor ranges
    vendor_result = apply vendor request
    vendor_readback = read current vendor values

    validate ASUS fields against verified platform data
    firmware_results = apply each ASUS field separately

    apply NVIDIA driver settings for recipe
    apply Whisper through module 6

    return {
        vendor_result,
        vendor_readback,
        dynamic_boost,
        nb_thermal_target,
        mode2,
        driver_settings,
        whisper
    }
```

### 17. Unresolved Values

| Field or operation | Unresolved part |
| --- | --- |
| ASUS `0x001200C0` | Unit, range, default, current state, and acknowledgement |
| ASUS `0x001200C2` | Unit, range, default, current state, and acknowledgement |
| ASUS `0x00120098` | Universal level list, current state, and acknowledgement |
| ASUS `0x00120099` | Semantics of bits `8..15` and above |
| NVIDIA offsets | Complete NVAPI structure/function identifiers |
| NVIDIA power/thermal | Complete NVAPI structure layouts for both versions |
| AMD ADL tuning | Complete request structures and readback contract |
| Intel/Qualcomm tuning | No editable backend exists in this schema |
| Adapter selection | Complete internal/eGPU ordering and hotplug rules |
| GPU fan control | Separate vendor APIs were found; no unified contract was recovered |

---

## Module 10. GPU Modes, MUX, and External GPU

### 1. Independent Backends

| Mechanism | Backend |
| --- | --- |
| Hybrid/UMA graphics status | ASUS WMI `0x00090020` |
| Physical display MUX | ASUS WMI `0x00090016` and NVIDIA DDS/AMD SAG |
| EDP mode | ASUS WMI `0x0009001B` |
| External GPU dock status | ASUS WMI `0x00090017/18` |
| Internal dGPU/eGPU selector | ASUS WMI `0x00090019` |
| GPU-switch capability bits | ASUS WMI `0x0009001C` |
| External-GPU PCIe generation | ASUS WMI `0x0006005B` |
| Dock configuration, fan, and LED | HID Feature report `0x5E` |
| NVIDIA display switch | DDS vendor API |
| AMD display switch | SAG vendor API |

Eco, Standard, Ultimate, and Optimized are recipes over these mechanisms,
not values of one firmware enum.

### 2. Graphics status

```text
raw = DSTS(0x00090020)
```

| Field | Meaning |
| --- | --- |
| Unsupported | `raw == 0xFFFFFFFE` |
| Present | `(raw & 0x00010000) != 0` |
| State | `raw & 0xFFFF` |

Known states:

| Low value | Mode |
| ---: | --- |
| `0` | Hybrid |
| `1` | UMA/Eco |

```text
function read_graphics_status():
    raw = DSTS(0x00090020)
    reject transport failure
    reject known DSTS error sentinels
    require (raw & 0x00010000) != 0

    state = raw & 0xFFFF
    require state in {0, 1}
    return HYBRID if state == 0 else UMA
```

One Armoury caller separately compares the entire response with `0x00010000`;
this is the same valid Hybrid state.

### 3. Display MUX and EDP

| Device ID | Operation |
| ---: | --- |
| `0x00090016` | `DSTS/DEVS`, firmware display-MUX branch |
| `0x0009001B` | `DEVS(0/1)`, EDP mode |

Firmware MUX and the current vendor display path are stored separately.

NVIDIA DDS enums:

| Enum | Value | Meaning |
| --- | ---: | --- |
| `MuxState` | `0` | Unknown |
| `MuxState` | `1` | iGPU |
| `MuxState` | `2` | dGPU |
| `SwitchType` | `0` | Invalid |
| `SwitchType` | `1` | Auto |
| `SwitchType` | `2` | Manual |

After an automatic DDS switch, Armoury waits:

```text
300 ms
```

AMD uses SAG instead of DDS. WMI may store the firmware policy, while DDS/SAG
changes the current display path; neither operation replaces the other.

### 4. Optimized/Auto

Optimized computes its target at runtime:

```text
function optimized_target(state):
    if state.power_source == AC:
        return HYBRID

    if state.external_display_connected:
        return HYBRID

    if state.active_gpu_process_blocker:
        return HYBRID

    if state.vbios_update_in_progress:
        return HYBRID

    return UMA
```

Application includes the vendor lifecycle:

```text
evaluate target
validate display topology
stop/prepare affected services
execute NVIDIA DDS or AMD SAG switch
restart/rebind vendor driver where required
re-enumerate displays and GPU state
verify final state
```

Process blockers, VBIOS update, and external display state are not contained in
`DSTS 0x00090020`.

### 5. eGPU selection

| Operation | Device ID | Values |
| --- | ---: | --- |
| Dock connected | `DSTS 0x00090017` | `0` disconnected, `1` connected |
| GPU selection | `DEVS 0x00090019` | `0` internal dGPU, `1` eGPU |
| Switching support | `DSTS 0x0009001C` | Bits `0..2` |

The NVIDIA fallback checks bit `0` of response `0x0009001C`.

For the vendor selector:

```text
EVendor 0x100 -> 0x101
EVendor 0x200 -> 0x201
```

The meaning of the remaining vendor-specific bits is unresolved.

`DEVS 0x00090019`:

```text
status = DEVS(0x00090019, target)

if status > 1:
    return FirmwareRejected(status)

wait 8000 ms
continue service/driver/display/dock lifecycle
```

Firmware event `0xC2` adds:

```text
3000 ms
```

A response of `0` or `1` confirms only acceptance of the WMI stage, not
completion of the switch.

### 6. External-GPU PCIe generation

```text
DSTS/DEVS(0x0006005B)
```

| Value | Generation |
| ---: | --- |
| `1` | Gen1 |
| `2` | Gen2 |
| `3` | Gen3 |
| `4` | Gen4 |
| `5` | Gen5 |

Writing default `3` is part of the reboot lifecycle. The value is not applied
as a normal runtime slider:

```text
validate value in 1..5
write DEVS
record pending generation
expose requires_reboot
verify DSTS after reboot
```

### 7. External GPU dock discovery

The endpoint must match every field:

| Field | Value |
| --- | --- |
| VID | `0x0B05` |
| PID | `0x1970` or `0x1A9A` |
| Usage Page | `0xFF31` |
| Usage | `0x0080` |
| Feature Report ID | `0x5E` |
| Report length | From the HID descriptor |

Handshake, `16 bytes`:

```text
5E 41 53 55 53 20 54 65 63 68 2E 49 6E 63 2E 00
```

ASCII payload:

```text
ASUS Tech.Inc.\0
```

```text
function dock_handshake(endpoint):
    length = endpoint.feature_report_length(0x5E)
    require length >= 16

    request = zeroes(length)
    request[0..15] = handshake

    require HidD_SetFeature(request, length)
    FlushFileBuffers(endpoint)

    response = request prefix padded to length
    require HidD_GetFeature(response, length)
    require response[0..15] == handshake
```

All read commands use the descriptor-derived Feature length, SetFeature,
flush, GetFeature, and echo validation.

### 8. Dock commands

| Operation | Request | Response |
| --- | --- | --- |
| Serial | `5E CE 01` | Echo; raw bytes `3..FeatureLen-1` |
| eGPU ID | `5E CE 03` | Echo; payload begins at byte `3` |
| EGC config read | `5E CE 02` | Echo; serialized block begins at byte `3` |
| EGC config write | `5E CF 02 + EGC` | SetFeature only |
| Factory fan table `0..2` | `5E D0 01..03` | Bytes `3..18`, `16 bytes` |
| Fan lower limits | `5E D0 04` | Bytes `3..10`, `8 bytes` |
| User fan curve | `5E D1 01 + 16 bytes` | SetFeature only |
| Disable custom fan | `5E D1 02` | SetFeature only |
| Fan telemetry | `5E C0 01 01` | Fields at `12..13`, `20..21` |
| Dock LED on | `5E C5 50` | SetFeature only |
| Dock LED off | `5E C5 00` | SetFeature only |

The factory-table API accepts index `0..2` and sends selector
`index + 1`.

Dock fan tables are raw `16-byte` blocks. The built-in notebook curve format
from Module 5 does not apply to them without separate confirmation.

### 9. Dock fan telemetry

```text
request = [5E, C0, 01, 01]
```

```text
require response length >= 22
require response[0..3] == [5E, C0, 01, 01]

fan_speed_raw =
    read_u16_le(response[12..14])

fan_acoustic_raw =
    read_u16_le(response[20..22])
```

Scaling and physical units for both fields are unresolved.

Fan/config/LED writes have no protocol acknowledgement. Success means
a successful `HidD_SetFeature`.

### 10. EGC configuration

Header:

| Offset | Type | Field |
| ---: | --- | --- |
| `0` | LE `u32` | Magic `0xFFEE0011` |
| `4` | LE `u16` | Record count |
| `6` | LE `u16` | Declared serialized length |
| `8` | LE `u32` | Format version |
| `12` | LE `u32` | Checksum |
| `16` | bytes | First variable record |

Checksum:

```text
sum every byte in [0, declared_length)
except offsets 12..15
with u32 wrapping accumulation
```

Base record, `16 bytes`:

| Offset | Type | Field |
| ---: | --- | --- |
| `0` | LE `u32` | Device ID |
| `4` | LE `u32` | Subsystem ID |
| `8` | `u8` | Feature version `1..3` |
| `9` | `u8` | Base feature mask |
| `10` | LE `u16` | GPU feature mask |
| `12` | LE `u16` | NVIDIA feature mask |
| `14` | `u8` | Reserved/raw |
| `15` | `u8` | Whisper feature mask |

Variable fields:

```text
if GPU feature bit 0:
    append GpuParameter #0, 24 bytes

if GPU feature bit 1:
    append GpuParameter #1, 24 bytes

if NVIDIA feature bit 0:
    append NvidiaSetting #0, 24 bytes

if NVIDIA feature bit 1:
    append NvidiaSetting #1, 24 bytes

if feature_version >= 2:
    for bit in {0,1,2} of Whisper mask:
        if bit is set:
            append WhisperMode, 8 bytes

if feature_version >= 3
   and base feature bit 3:
    if GPU feature bit 8:
        append GPU extension #0, 16 bytes
    if GPU feature bit 9:
        append GPU extension #1, 16 bytes
    if NVIDIA feature bit 0:
        append NVIDIA extension #0, 8 bytes
    if NVIDIA feature bit 1:
        append NVIDIA extension #1, 8 bytes
```

Structures:

```text
GpuParameter, six LE i32:
    Saves, Balance, Turbo, Manual, Upper, Lower

NvidiaSetting, six LE u32:
    ID, Windows, Saves, Balance, Turbo, Manual

WhisperMode, two LE u32:
    SPL, MinFPS
```

Parser:

```text
function parse_egc(buffer):
    require len(buffer) >= 16
    require magic == 0xFFEE0011
    require feature versions in 1..3

    declared = read_u16_le(buffer[6..8])
    require 16 <= declared <= len(buffer)
    require checksum(buffer[0..declared]) matches

    cursor = 16
    repeat record_count times:
        parse 16-byte base
        parse only extensions selected by masks/version
        require cursor <= declared after every field

    require cursor == declared
```

Write:

```text
serialized = encode records and checksum
require 3 + len(serialized) <= FeatureReportByteLength

request =
    [5E, CF, 02]
    + serialized
    + zero padding

HidD_SetFeature(full descriptor length)
```

### 11. Complete Algorithm

```text
function initialize_gpu_modes():
    graphics = probe DSTS 0x00090020
    mux = probe DSTS 0x00090016
    dock = probe DSTS 0x00090017
    switch_caps = probe DSTS 0x0009001C
    pcie_generation = probe DSTS 0x0006005B

    vendor_display =
        initialize NVIDIA DDS or AMD SAG

    dock_endpoint =
        enumerate exact VID/PID/usage/RID match

    if dock_endpoint exists
       and dock_handshake succeeds:
        dock_serial = read CE 01
        dock_gpu_id = read CE 03
        egc = read, validate and parse CE 02
        dock_fan_tables = read D0 01..04

    return independent capabilities and states
```

```text
function switch_gpu_mode(recipe, state):
    target =
        resolve recipe using power, displays,
        process blockers and VBIOS state

    validate target with WMI and vendor capabilities
    execute firmware and DDS/SAG stages in platform-defined order
    wait required 300/3000/8000 ms stage delays
    restart affected services/driver
    re-enumerate GPU and displays
    verify WMI and vendor final state

    if any stage fails:
        return partial stage results
```

### 12. Unresolved Values

| Field or operation | Unresolved part |
| --- | --- |
| `0x00090016` | Complete raw enum and command acknowledgement |
| `0x00090018` | Exact role in the dock connection lifecycle |
| `0x0009001B` | Names of EDP states `0/1` |
| `0x0009001C` | Semantics of support bits `1` and `2` |
| Optimized | Complete portable driver/service transaction and rollback |
| eGPU selector | Complete BitLocker/display/service ordering |
| Dock fan tables | Byte semantics, units, and constraints |
| Dock telemetry | Scaling and units |
| Dock writes | Protocol acknowledgement/readback are absent |
| EGC base offset `14` | Purpose |

---

## Module 11. Display, Refresh, Overdrive, Mini-LED, and GameVisual

### 1. ASUS WMI IDs

| Device ID | Consumer |
| ---: | --- |
| `0x00060091` | ESS |
| `0x00090016` | G-Sync/MUX support branch |
| `0x00130022` | Boot sound |
| `0x00050036` | Touchscreen |
| `0x00130024` | Windows key |
| `0x00060077` | Pad mode |
| `0x0005001C` | Display profile and refresh values |
| `0x0005001E` | Backlight/mini-LED v1 |
| `0x0005002E` | Balance backlight/mini-LED v2 |
| `0x0005002A` | ABOT/screen auto brightness |

Capability checks:

| Probe ID | Required bit |
| ---: | ---: |
| `0x00090029` | `0x100000` |
| `0x0005002A` | `0x200000` |
| `0x00090016` | `0x10000` in the new branch; `0x8` in the old branch |
| `0x00130022` | `0x40` |
| `0x00050036` | `0x200` |
| `0x0005001C` | `0x8000` |
| `0x0005001E` | `0x20000` |
| `0x0005002E` | `0x400000` |
| `0x00130023` | `0x2` |
| `0x00100023` | `0x800000` |

For ESS, boot sound, touchscreen, Windows key, display profile,
backlight/mini-LED, balance-backlight, and ABOT, the corresponding Armoury
setters accept a write only when the WMI response is `1`.

This check remains command-specific; it does not apply to generic `DEVS`.

### 2. Display Profile and Refresh

```text
DSTS(0x0005001C) -> buffer response
```

| Offset | Type | Field |
| ---: | --- | --- |
| `0` | LE `u32` | Status/current low bits |
| `4` | LE `u16` | UHD refresh value |
| `6` | LE `u16` | FHD refresh value |

Minimum length of the full response:

```text
8 bytes
```

```text
function read_display_profile():
    response = DSTS_buffer(0x0005001C)
    require transport success
    require len(response) >= 8

    return {
        raw_status: read_u32_le(response[0..4]),
        uhd_refresh: read_u16_le(response[4..6]),
        fhd_refresh: read_u16_le(response[6..8])
    }
```

The scalar `DSTS` helper drops bytes `4..7` and is unsuitable for this command.

### 3. G-Sync/MUX support mapping

The Utility branch converts the low nibble of `DSTS(0x00090016)`:

| Low nibble | Support mode |
| ---: | ---: |
| `1` | `0` |
| `0` | `1` |
| other | Unsupported/mode `2` |

```text
low = raw & 0x0F
support_mode =
    0 if low == 1
    1 if low == 0
    2 otherwise
```

This is the support enum of a specific Utility caller. The current physical MUX
state and DDS/SAG state from Module 10 are stored separately.

### 4. Panel Overdrive

An external backend is used when capability bit `0x80` is set.

Registry:

```text
HKLM\SOFTWARE\ASUS\GamingACUtility
    ODControlPath
```

The loaded DLL must export:

```text
IsInstalled()
Get(key, wchar_buffer)
Set(key, value)
```

Read:

```text
Get(L"Mode", output[5])

"1" -> enabled
"0" -> disabled
other/error -> unknown state 2
```

Write:

```text
Set(L"Mode", L"1")
Set(L"Mode", L"0")
```

One identified DLL with this API reads `Mode` from a ProgramData INI and sends
the change to a hidden GameVisual window through a Windows message. It contains
no hardware panel-overdrive command.

The presence of `Get/Set/IsInstalled` confirms only an external software adapter.
The hardware transport is determined by the selected `ODControlPath` DLL and
was not recovered in this path.

### 5. GameVisual

GameVisual sends an AsusSplendid process request, not a generic ASUS WMI/HID
packet.

The command-line/pipe payload is built as:

```text
"%d %d %d %s %s"
```

Alternatively, a three-integer variant is used.

Identified mode IDs:

```text
11, 13, 17, 21, 22, 23, 24, 25
```

Known values:

| Field | Value |
| --- | --- |
| EyeCare mode | `17` |
| EyeCare `Value` | EC level |
| Default color temperature | `50` |
| Color-space IDs | `0..4` |

HDR:

```text
enable/request:
    RequestSplendid(18, 2)

AMD HDR off:
    RequestSplendid(18, 0)
```

No LUT, ICC/color transform, or direct firmware protocol follows from this
process API.

### 6. Fn Lock, Touchpad, and Panel Power Saving

| Function | Backend |
| --- | --- |
| FnKeyLock | HCONTROL/PostMessage |
| Touchpad | HCONTROL plus registry cache |
| PanelPowerSaving | Registry `ASUSFRQ`, value `RefreshFlag` |

`RefreshFlag` describes the state of a Windows component and is not firmware
capability/readback.

### 7. Linux backend selection

```text
panel overdrive
mini-LED mode
panel HD mode
screen auto brightness
    -> exported firmware attributes

display brightness
    -> /sys/class/backlight

refresh rate and display mode
    -> DRM connector/mode APIs
```

Each Linux attribute is checked independently. The presence of Windows
`ODControlPath` or AsusSplendid does not create a Linux capability.

### 8. Complete Algorithm

```text
function initialize_display_controls():
    raw_capabilities = probe every relevant WMI ID

    if display-profile bit is present:
        profile = read 8-byte DSTS buffer 0x0005001C

    if panel-overdrive external bit is present:
        resolve signed ODControlPath
        require IsInstalled()
        read Mode through external adapter

    initialize DRM/backlight or platform-equivalent backend

    expose each control only when its actual backend
    and command-specific capability are both available
```

```text
function set_display_control(control, value):
    validate control-specific enum/range

    if control uses ASUS WMI:
        response = DEVS(control.id, value)
        require response == 1

    if control uses OD adapter:
        require external Set("Mode", value) succeeds
        read external Get("Mode")

    if control uses DRM/backlight:
        write through that backend
        read back current state
```

### 9. Unresolved Values

| Field or operation | Unresolved part |
| --- | --- |
| Capability IDs without a complete caller | Complete state/enum mappings |
| `0x0005001C` low dword | All status bits |
| Panel Overdrive | Hardware transport inside an arbitrary `ODControlPath` |
| GameVisual | Firmware/LUT/ICC contract and Linux equivalent |
| Fn lock/touchpad | Complete HCONTROL event/query map |
| PanelPowerSaving | Relationship between registry cache and actual panel state |

---

## Module 12. Custom Hotkeys, SmartWheel, and System Switches

### 1. Custom-hotkey HID endpoint

Custom-hotkey commands are sent through HID Feature report `0x5D`.
The buffer length comes from the descriptor for Feature report `0x5D`, including byte
report ID.

```text
function feature_exchange(command):
    require descriptor contains Feature report 0x5D
    require len(command) <= FeatureReportByteLength

    request = zero_buffer(FeatureReportByteLength)
    request[0 .. len(command)] = command
    require SetFeature(request)

    response = zero_buffer(FeatureReportByteLength)
    response[0] = 0x5D
    require GetFeature(response)
    return response
```

Write-only commands use only `SetFeature`. The logical command size does not
replace the HID report size: the transport always receives the complete
`FeatureReportByteLength`.

### 2. Status and Capability

Status request:

```text
5D 05 20 31 00 10
```

Response fields:

| Offset | Field |
| ---: | --- |
| `0..4` | Echo `5D 05 20 31 00` |
| `10` | Firmware generation |
| `15`, bit `0x01` | Custom-hotkey support when generation `>= 0x22` |
| `6`, bit `0x02` | Custom-hotkey support when generation `< 0x22` |

```text
function probe_custom_hotkeys():
    response = feature_exchange([5D, 05, 20, 31, 00, 10])

    require len(response) >= 11
    require response[0..5] == [5D, 05, 20, 31, 00]

    generation = response[10]

    if generation >= 0x22:
        require len(response) >= 16
        supported = (response[15] & 0x01) != 0
    else:
        supported = (response[6] & 0x02) != 0

    return { transport_ok: true, generation, supported }
```

A successful HID exchange with the capability bit clear means the endpoint is
accessible but has no custom-hotkey capability.

### 3. Layout

Request:

```text
5D 9F 01 00
```

Response:

| Offset | Field |
| ---: | --- |
| `0..2` | Echo `5D 9F 01` |
| `4` | Total number of positions |
| `5 .. 5 + count - 1` | Position IDs |

The group is determined by the position byte itself:

| Position | Group |
| ---: | --- |
| `< 0x20` | Horizontal |
| `>= 0x20` | Vertical |

Armoury accepts these group sizes:

| Group | Permitted number of positions |
| --- | --- |
| Horizontal | `4` or `5` |
| Vertical | `0` or `4` |

```text
function read_hotkey_layout():
    response = feature_exchange([5D, 9F, 01, 00])

    require len(response) >= 5
    require response[0..3] == [5D, 9F, 01]

    count = response[4]
    require 5 + count <= len(response)

    positions = response[5 .. 5 + count]
    horizontal = [p for p in positions if p < 0x20]
    vertical   = [p for p in positions if p >= 0x20]

    if len(horizontal) != 4 and len(horizontal) != 5:
        horizontal = []

    if len(vertical) != 0 and len(vertical) != 4:
        vertical = []

    ordered_positions = horizontal + vertical

    return {
        ordered_positions,
        horizontal,
        vertical
    }
```

Order within each group is preserved. The configuration response contains
horizontal-group functions first, then vertical-group functions.

### 4. Current Assignments

Request:

```text
5D 9F 02 00
```

Response:

| Offset | Field |
| ---: | --- |
| `0..2` | Echo `5D 9F 02` |
| `4` | Number of assignments |
| `5 .. 5 + count - 1` | Function IDs |

Positions are not repeated in the configuration response. They come from the layout response.

```text
function read_hotkey_assignments(layout):
    response = feature_exchange([5D, 9F, 02, 00])

    require len(response) >= 5
    require response[0..3] == [5D, 9F, 02]

    count = response[4]
    require count == len(layout.ordered_positions)
    require 5 + count <= len(response)

    assignments = {}
    for i in 0 .. count:
        position = layout.ordered_positions[i]
        function = response[5 + i]
        assignments[position] = function

    return assignments
```

Verified response from device `0B05:19B6`, generation `0x23`:

```text
status:
5D 05 20 31 00 10 01 40 00 04 23 04 01 00 46 03
11 02 00 00 00 00 00 00 00 00 FF 03 01 00 00 00

layout:
5D 9F 01 00 04 03 04 05 06 00 00 00 00 00 00 00
11 02 00 00 00 00 00 00 00 00 FF 03 01 00 00 00

config:
5D 9F 02 00 04 02 03 01 04 00 00 00 00 00 00 00
11 02 00 00 00 00 00 00 00 00 FF 03 01 00 00 00
```

Decoded mapping:

| Position | Function ID |
| ---: | ---: |
| `0x03` | `2` |
| `0x04` | `3` |
| `0x05` | `1` |
| `0x06` | `4` |

### 5. Writing One Assignment

Packet:

```text
5D 9F 03 01 key_index function_id
```

| Offset | Field |
| ---: | --- |
| `0` | Report ID `0x5D` |
| `1` | Command `0x9F` |
| `2` | Write selector `0x03` |
| `3` | Count `1` |
| `4` | Key/position index |
| `5` | Function ID |

Permitted `function_id` range:

```text
0x00 .. 0x17
```

Armoury replaces a value outside this range with `0`. An API implementation
should return an invalid-argument error so that an invalid assignment does not
silently become function `0`.

```text
function set_one_hotkey(layout, key_index, function_id):
    require key_index in layout.ordered_positions
    require 0 <= function_id <= 0x17

    packet = [5D, 9F, 03, 01, key_index, function_id]
    require SetFeature(pad(packet, FeatureReportByteLength))
```

Firmware acknowledgement is absent. The result is verified by repeating the
configuration query.

### 6. Bulk Write

Packet:

```text
5D 9F 03 count
    function_id_0 key_index_0
    function_id_1 key_index_1
    ...
```

In the bulk packet, `function_id` comes first and `key_index` second. This is the
reverse of offsets `4` and `5` in the single-assignment command.

Maximum per packet:

```text
16 assignments
```

```text
function set_hotkeys_bulk(layout, requested_assignments):
    require every key_index is present in layout.ordered_positions
    require every function_id is in 0x00..0x17

    for chunk in chunks(requested_assignments, 16):
        packet = [5D, 9F, 03, len(chunk)]

        for (key_index, function_id) in chunk:
            packet.append(function_id)
            packet.append(key_index)

        require len(packet) <= FeatureReportByteLength
        require SetFeature(pad(packet, FeatureReportByteLength))

    current = read_hotkey_assignments(layout)
    require current contains every requested pair
```

The final readback is a check performed by the calling implementation; the
identified Armoury setter does not perform it after each write.

### 7. SmartWheel endpoint

SmartWheel uses a separate HID collection:

| Field | Value |
| --- | ---: |
| Vendor ID | `0x0B05` |
| Product ID | `0x18C6` |
| Debug Product ID | `0x1866` |
| Usage page | `0xFF31` |
| Usage | `0x79` |
| Report ID | `0x5D` |

The status request matches the custom-hotkey request:

```text
5D 05 20 31 00 10
```

SmartWheel is supported when:

```text
len(response) >= 15
and (response[14] & 0x08) != 0
```

The custom-hotkey bit and SmartWheel bit are read independently, even if both
branches use report ID `0x5D`.

### 8. SmartWheel input events

In the Input report, the event is in `byte 1`:

| Byte `1` | Event |
| ---: | --- |
| `0xF0` | Long press |
| `0xF1` | Short press |
| `0xF2` | Wheel up |
| `0xF3` | Wheel down |

Outside the settings screen, `byte 2` contains the current mode.

```text
function decode_smartwheel_input(report):
    require len(report) >= 3
    require report[0] == 0x5D

    event = {
        F0: LONG_PRESS,
        F1: SHORT_PRESS,
        F2: WHEEL_UP,
        F3: WHEEL_DOWN
    }.get(report[1])

    if event is None:
        return UNKNOWN_EVENT

    return { event, mode: report[2] }
```

### 9. SmartWheel writes

| Operation | Logical command |
| --- | --- |
| Set mode | `5D F1 F1 mode` |
| Long-press acknowledgement | `5D F0 F0` |
| Reset | `5D F1 F1 00` |

Mode table:

| Mode | Function |
| ---: | --- |
| `0` | Volume |
| `1` | Vertical scroll |
| `2` | Microphone |
| `3` | Panel brightness |
| `4` | Keyboard brightness |
| `5` | Task switch |
| `6` | Performance |
| `99` | Purpose unresolved |

```text
function set_smartwheel_mode(mode):
    require mode in [0, 1, 2, 3, 4, 5, 6]
    SetFeature(pad([5D, F1, F1, mode], FeatureReportByteLength))

function acknowledge_smartwheel_long_press():
    SetFeature(pad([5D, F0, F0], FeatureReportByteLength))

function reset_smartwheel():
    SetFeature(pad([5D, F1, F1, 00], FeatureReportByteLength))
```

These commands return no protocol acknowledgement. Value `99`
is present in the Armoury table, but its hardware meaning is unresolved,
so it is not included among permitted setter values.

### 10. ESS, Touchscreen, Windows Key, and Pad Mode

| Function | ASUS WMI Device ID | Write result |
| --- | ---: | --- |
| ESS | `0x00060091` | Success only with response `1` |
| Touchscreen | `0x00050036` | Success only with response `1` |
| Windows key | `0x00130024` | Success only with response `1` |
| Pad mode | `0x00060077` | Enum and acknowledgement were not recovered |

Camera, microphone, and touchpad use a mixture of HCONTROL, OS APIs, and the
registry. The identified branches do not provide a single firmware setter for
these three switches.

### 11. Complete Initialization Algorithm

```text
function initialize_hotkey_devices():
    for each ASUS HID collection:
        parse descriptor per report ID

        if Feature report 0x5D is absent:
            continue

        status = feature_exchange([5D, 05, 20, 31, 00, 10])
        validate status echo and length

        if custom-hotkey generation bit is set:
            layout = read_hotkey_layout()
            assignments = read_hotkey_assignments(layout)
            expose custom-hotkey API for this endpoint

        if endpoint matches SmartWheel topology
           and response[14] bit 3 is set:
            subscribe to descriptor-sized Input reports
            expose SmartWheel event and mode API
```

Custom hotkeys and SmartWheel may reside on different HID collections of the
same USB device. The endpoint is stored together with its detected role; neither
PID nor report ID alone determines the interface's purpose.

### 12. Unresolved Values

| Field or operation | Unresolved part |
| --- | --- |
| Custom-hotkey `function_id` | Complete table of user functions `0x00..0x17` |
| Assignment writes | Firmware acknowledgement is absent |
| SmartWheel mode `99` | Hardware semantics |
| SmartWheel writes | Firmware acknowledgement and separate mode readback |
| Pad mode | Enum, write mapping, and acknowledgement |
| Camera/microphone/touchpad | HCONTROL event/query/write contracts |

---

## Module 13. AIO: Fan, Pump, LCD, and Integrated Storage

### 1. Controller Families

The AIO HAL contains separate implementations:

```text
I829Ex
S433
S452
S452Ev
S452Mx
S750
S5F9
S7R7
ST9615
AR32
```

In the fan scheduler, controller type selects:

| Controller type | Family |
| ---: | --- |
| `1` | `I829Ex` |
| `3` | `S452` |
| `5` | `S750` |
| `9` | `S5F9` |

In the Matrix hardware-monitor path, type `7` selects `S452Mx`.

Framework dispatch IDs:

| Dispatch | Logical operation | Confirmed family paths |
| ---: | --- | --- |
| `12` | Clear scheduler | AR32, S452, S750, and other scheduler paths |
| `13` | Run scheduler | Several family paths |
| `14` | Hardware-monitor player/status object | S5F9, S750, S7R7 |
| `15` | Stop/reset active device mode | Family-specific |
| `16` | Read chip info | S750, ST9615 |
| `17` | Write chip info | S750, ST9615, and other family paths |
| `18` | Media transfer | S452Mx, S750 |
| `19` | Get device info | S5F9, S750, S7R7 |
| `20` | Get device status | S5F9, S750, S7R7 |
| `21` | Set device status | AR32, S452Mx, S5F9, S750, S7R7 |
| `22` | Get disk info | S5F9, S750, S7R7 |
| `24` | Delete/format media | S750 |
| `25` | Get pump sensor data | S5F9, S750 |
| `26` | Get fan RPM | S750 |
| `27` | Family-specific auxiliary value | Semantics depend on the family |
| `29` | Matrix AuraSync registry/routing | S452Mx |
| `31`, `32` | Matrix scheduler operations | S452Mx |

The dispatch ID selects a method on the family object. It is not sent over USB.
For example, dispatch `21` means a Matrix LED option on `S452Mx`, but LCD/device status on
`S750`.

### 2. HID discovery

```text
function discover_aio(family_table):
    enumerate present HID interfaces

    for each interface:
        open with read/write and shared read/write
        read HIDD_ATTRIBUTES

        for each identity in family_table:
            if VendorID == identity.vendor
               and ProductID == identity.product:
                retain path, family and interface tag
```

Number of identity records in the identified family tables:

| Family | Records |
| --- | ---: |
| S452Ev | `2` |
| S5F9 | `2` |
| S750 | `7` |
| S7R7 | `1` |

Confirmed S750 Product IDs:

| Decimal PID | Hex PID |
| ---: | ---: |
| `6536` | `0x1988` |
| `6752` | `0x1A60` |
| `6818` | `0x1AA2` |
| `6874` | `0x1ADA` |
| `6878` | `0x1ADE` |
| `6968` | `0x1B38` |
| `6993` | `0x1B51` |

Confirmed PID for S5F9:

```text
7115 = 0x1BCB
```

A retail model name is not inferred from these PIDs. Runtime identity is stored as
`VID:PID + interface path + family`.

### 3. Common 65-Byte Transport

S750, S5F9, S7R7, and S452Mx use a fixed HID report length of
`65 bytes`. The length does not come from `FeatureReportByteLength`.

```text
report[0] = 0xEC
report[1] = opcode
report[2..64] = command-specific data and zero padding
```

Write:

```text
function write65(report):
    require len(report) == 65
    require handle is valid

    reset write event
    result = overlapped WriteFile(report, 65)

    if result is pending:
        require write event is signalled within 100 ms

    purge/cancel TX and RX queues
    return transport result
```

Read:

```text
function read65(timeout):
    response = zero_buffer(65)
    clear communication error state
    reset read event
    result = overlapped ReadFile(response, 65)

    if result is pending:
        require read event is signalled within timeout

    purge/cancel TX and RX queues
    return response
```

A response belongs to the request if:

```text
response[1] == request_opcode
or request_opcode == (response[1] | 0x80)
```

After the opcode matches:

```text
response[2] == 0 -> command success
response[2] != 0 -> device error
```

A successful `WriteFile` confirms only the transport.

### 4. Locking, Retries, and Response Filtering

| Family | Family mutex timeout | Additional global mutex |
| --- | ---: | --- |
| S750 | `2000 ms` | `4000 ms`, except in file-write mode |
| S5F9 | `10000 ms` | No confirmed shared lock |
| S7R7 | `10000 ms` | No confirmed shared lock |
| S452Mx | `10000 ms` | No confirmed shared lock |

S750 command exchange:

```text
function s750_command(logical_packet, command_delay, file_write_mode):
    lock family mutex, timeout 2000 ms

    if not file_write_mode:
        lock global mutex, timeout 4000 ms

    request = pad(logical_packet, 65)
    opcode = request[1]
    require write65(request)
    sleep(command_delay)

    for attempt in 1..3:
        sleep(10 ms)

        response = read65(timeout = 100 ms)
        if read failed:
            reset transport
            sleep(200 ms)
            continue

        if response_matches_opcode(response, opcode):
            success = response[2] == 0
            break

    sleep(5 ms)
    release acquired mutexes
    return success, response
```

After the first read, S5F9, S7R7, and S452Mx continue receiving reports with a
`10 ms` pause until the required opcode is found or a read fails. The identified
implementation does not limit the number of unrelated reports; a portable backend
must bound the entire exchange with one deadline while retaining opcode filtering.

Separate S750 asynchronous file-operation report:

```text
response[0] == 0xEE
response[1] == 0x13
(response[2] & 0xFB) == 0
```

It is handled by the file-operation path and does not replace the normal response
`0xEC/opcode/status`.

### 5. Opcode map

Logical request prefixes:

| Opcode | Request | Operation |
| ---: | --- | --- |
| `0x11` | `EC 11 ...` | Set LCD clock |
| `0x1A` | `EC 1A flags pump fan 00` | Pump/fan configuration |
| `0x21` | `EC 21 00 00 value` | S750 fan-hub configuration |
| `0x44` | `EC 44 01 00 ...` | S452Mx Matrix LED option |
| `0x51` | `EC 51 ...` | Display mode/media playback |
| `0x52` | `EC 52 ...` | Hardware-monitor layout |
| `0x53` | `EC 53 ...` | Hardware-monitor text |
| `0x55` | `EC 55 ...` | Banner background/text stage |
| `0x5C` | `EC 5C ...` | LCD/device status write/reset |
| `0x70` | `EC 70 ...` | Storage format/file control |
| `0x71` | `EC 71 01 01` | Storage-info refresh |
| `0x72` | `EC 72 01 ...` | File index/source selection |
| `0x73` | `EC 73 operation` | File operation |
| `0x7F` | `EC 7F 02 size24 ...` | Stream-transfer enable |
| `0x82` | `EC 82` | MCU firmware string |
| `0x99` | `EC 99` | Pump/fan/outlet sensor block |
| `0x9A` | `EC 9A` | Pump/fan configuration read |
| `0xA0` | `EC A0` | Four fan RPM values |
| `0xA1` | `EC A1` | Fan-hub duty/status |
| `0xAF` | `EC AF` | PLC firmware version |
| `0xD0` | `EC D0` | S750 feature/support probe |
| `0xDC` | `EC DC` | LCD/device status read |
| `0xF1` | `EC F1` | Storage capacity/media counters |

This opcode map applies to the S750/S5F9/S7R7/S452Mx HID branch. I829Ex and
the standard S452 use a different lower-level backend.

### 6. Pump/fan read-modify-write

The scheduler passes two values:

```text
-1 -> preserve the current field
0..255 -> write a new field
```

S750 and S5F9:

```text
function set_pump_fan(requested_pump, requested_fan, pid):
    repeat complete sequence at most 3 times:
        old = command([EC, 9A], delay = 200 ms)
        if transport failed or old.status != 0:
            continue

        flags = old[3]
        pump = old[4] if requested_pump == -1 else requested_pump
        fan  = old[5] if requested_fan  == -1 else requested_fan

        if uses_new_layout(pid):
            flags = 1

        packet = zero_buffer(65)
        packet[0..5] = [EC, 1A, flags, pump, fan, 00]

        if command(packet, delay = 200 ms) succeeds:
            break

    require write succeeded
```

S750 layout groups:

| PID | Layout | `flags = 1` | Additional `SetFanHubConfig` |
| ---: | --- | --- | --- |
| `0x1988` | Old | No | Yes |
| `0x1A60` | Old | No | Yes |
| `0x1AA2` | New | Yes | No |
| `0x1ADA` | New | Yes | No |
| `0x1ADE` | New | Yes | No |
| `0x1B38` | New | Yes | No |
| `0x1B51` | New | Yes | No |

S5F9 PID `0x1BCB` also writes `flags = 1`.

S750 fan-hub command:

```text
function set_fan_hub_config(value):
    if value == -1:
        return without command

    value = clamp(value, 0, 255)

    packet = zero_buffer(65)
    packet[0..1] = [EC, 21]
    packet[2..3] = [00, 00]
    packet[4] = value

    try command(packet, delay = 200 ms) at most 3 times
```

The upper API's mode argument is not serialized: bytes `2..3` remain zero.

S452 passes pump/fan scheduler bytes to family command `42`. I829Ex
uses the same logical command through its own backend. The lower-level packet
for command `42` is absent from this AIO implementation.

### 7. Pump sensor `0x99`

All variants send:

```text
request = [EC, 99]
delay = 100 ms
```

S750 parser:

| PID | Layout |
| ---: | --- |
| `0x1988`, `0x1A60` | A |
| `0x1AA2`, `0x1ADA`, `0x1ADE`, `0x1B38`, `0x1B51` | B |

```text
layout A:
    pump_rpm = read_u16_le(response[5..7])
    fan_rpm  = read_u16_le(response[7..9])
    outlet   = float(response[3] * 10 + response[4])

layout B:
    pump_rpm = read_u16_le(response[7..9])
    fan_rpm  = read_u16_le(response[10..12])
    outlet   = float(response[5] * 10 + response[6])
```

S5F9 PID `0x1BCB`:

```text
pump_rpm  = read_u16_le(response[7..9])
pump_duty = response[3]
fan_rpm   = read_u16_le(response[10..12])
outlet    = float(response[5] * 10 + response[6])
```

S452Mx:

```text
pump_rpm = read_u16_le(response[7..9])
outlet   = float(response[5] * 10 + response[6])
```

`outlet` is constructed from two decimal digits. The HAL performs no additional
division by `10`.

### 8. S750 external fan block

Available only for PIDs `0x1988` and `0x1A60`. Both requests run under
one family mutex with a `100 ms` delay.

`EC A0`:

```text
fan1_rpm = read_u16_le(response[5..7])
fan2_rpm = read_u16_le(response[7..9])
fan3_rpm = read_u16_le(response[9..11])
fan4_rpm = read_u16_le(response[3..5])
```

Fan-slot order: `5, 7, 9, 3`.

`EC A1`:

```text
fan_hub_percent = floor(100 * response[4] / 255)
```

### 9. S750 LCD/device status

Read:

```text
request = [EC, DC]
delay = 200 ms
```

If `response[2..19]` is entirely zero, the transport is reset and
the request is repeated. There are at most three attempts.

Conversion of the response to the upper API structure:

| Output offset | Source |
| ---: | --- |
| `0`, bool | `response[3] == 1` |
| `4`, u32 | `response[4]` |
| `8`, u32 | `response[5]` |
| `12`, bool | `response[8] != 0` |
| `16`, u32 | `response[7]` |
| `20`, u32 | `response[8]` |
| `24`, u32 | `response[9]` |
| `28`, u32 | `response[10]` |
| `32`, bool | `response[11] == 1` |
| `36`, u32 | `response[12]` |
| `40`, u32 | `response[13]` |
| `44`, u32 | `response[14]` |
| `48`, u32 | `response[15]` |

A write is performed only when `input.u32_at_16 == 100`:

| Report offset | Value |
| ---: | --- |
| `0..1` | `EC 5C` |
| `2` | `01` |
| `3` | `!input.bool_at_0` |
| `4` | `100` |
| `5` | `input.byte_at_8` |
| `6` | `!input.bool_at_12` |
| `7` | `100` |
| `8` | `input.byte_at_20` |
| `9` | `input.byte_at_24` |
| `10` | `input.byte_at_28` |
| `11` | `!input.bool_at_32` |
| `12` | `input.byte_at_36` |
| `13` | `input.byte_at_40` |
| `14` | `input.byte_at_44` |
| `15` | `input.byte_at_48` |
| `16..64` | `00` |

Delay:

```text
200 ms
```

If `input.u32_at_16 != 100`, the normal status packet is not sent.
The reset counter is incremented; after the fourth such call, this is sent:

```text
EC 5C 10 00
```

### 10. S5F9/S7R7 LCD/device status

Read request:

```text
EC DC
```

Common parser:

| Output field | Source |
| ---: | --- |
| `field_4` | `read_u16_le(response[3..5])` |
| `field_8` | `response[5]` |
| `field_12` | `response[6] != 0` |
| `field_16` | `response[10]` |
| `field_20` | `response[11]` |
| `field_24` | `response[12]` |
| `field_32` | `response[13]` |
| `field_36` | `response[14]` |
| `field_68` | `response[15]` |
| `field_40` | `response[9]` |
| `field_44` | `response[16]` |
| `field_48` | `response[17]` |
| `field_52` | `response[18]` |
| `field_60` | `response[19]` |
| `field_64` | `response[20]` |

Before writing `0x5C`, legacy mode `8` is converted:

```text
function normalize_mode(mode, file_source):
    if mode != 8:
        return mode
    return 8 if file_source != 0 else 34

function normalize_image_source(mode, image_source):
    if mode != 8:
        return image_source
    return image_source == 0
```

Two bytes in the S5F9/S7R7 serializer receive no confirmed value in the
recovered branch. A complete `0x5C` write packet for these families therefore
requires a capture; the listed read offsets and two normalizations do not depend
on those bytes.

Separate S5F9 display-mode change:

```text
packet = [EC, 51, mode]
delay = 10 ms
```

### 11. Firmware version

S750 MCU:

```text
request = [EC, 82]
delay = 5 ms
firmware_string = ASCII/NUL response beginning at response[3]
```

The HAL separately stores the substring at offset `11` within this string.

The PLC query runs only for S750 PIDs `0x1988` and `0x1A60`:

```text
request = [EC, AF]
delay = 5 ms
version components are response[3], response[11], response[12], response[13]
```

### 12. Storage Information and Format

Refresh:

```text
send command [EC, 71, 01, 01]
read one additional 65-byte asynchronous report
timeout = 2000 ms
```

Capacity/media counters:

```text
send command [EC, F1]
```

Multibyte counters are assembled in little-endian order. S750 selects different
media-count offsets for layout A (`0x1988`, `0x1A60`) and layout B (the other
confirmed S750 PIDs). The exact offsets and counter names were not recovered
from the current parser.

S750 format:

```text
repeat write [EC, 70, 5A, 01] until transport write succeeds
command delay = 5 ms

sleep 50 ms

send [EC, 70, A5, 01]
command delay = 1000 ms

read asynchronous report, timeout 2000 ms
require response prefix == [EE, 11, 00]
```

The first stage repeats the transport write, not the entire format operation.
The identified implementation has no upper bound for this loop.

### 13. File Selection and Media Operations

File index packet:

```text
EC 72 01 source_code index
```

Source mapping:

| API source | Device source code |
| ---: | ---: |
| `0` | `1` |
| `1` | `2` |
| `2` | `0` |

Delay:

```text
100 ms
```

File operation:

```text
packet = [EC, 73, operation]
delay = 5 ms if operation == 3 else 500 ms

read asynchronous report, timeout 2000 ms
require response prefix == [EE, 13, 00]
```

Media playback:

| Media type | `report[2]` |
| ---: | ---: |
| `0` | `0x11` |
| `1` | `0x10` |
| `2` | `0x14` |
| `3` | `0x08` |

```text
report[0..1] = [EC, 51]
report[2] = media_type_code
report[3] = 1 if source == 0 else 0
report[4] = index
delay = 5 ms
```

Stream-transfer enable framing:

```text
EC 7F 02 size24 ...
```

`size24` occupies three bytes. The complete chunk layout and transfer-completion
event were not recovered in the current analysis.

### 14. LCD clock

Command `0x11` writes each packed-BCD component to a separate byte:

| Offset | Value |
| ---: | --- |
| `0..1` | `EC 11` |
| `2` | `BCD(year since 1900)` |
| `3` | `BCD(month 1..12)` |
| `4` | `BCD(day)` |
| `5` | `BCD(weekday)`, with Sunday replaced by `7` |
| `6` | `12_hour_mode` |
| `7` | `BCD(hour)`, with `0` replaced by `12` in 12-hour mode |
| `8` | `BCD(minute)` |
| `9` | `BCD(second)` |
| `10` | `1` if hour `>= 12`, otherwise `0` |
| `11` | `daylight_saving_active` |
| `12..64` | `00` |

```text
BCD8(value) = packed BCD of the low two decimal digits
```

### 15. Hardware-Monitor Layout, Text, and Banner

| Opcode | Payload role |
| ---: | --- |
| `0x52` | Hardware-monitor layout |
| `0x53` | Text |
| `0x55` | Banner background/text stage |

Maximum length of one text line:

| PID | Characters |
| ---: | ---: |
| `0x1988`, `0x1A60` | `11` |
| `0x1AA2`, `0x1ADA`, `0x1ADE`, `0x1B38`, `0x1B51` | `15` |

The text packet is retried at most three times. After configuration, display
mode:

```text
4
```

Glyph encoding, font identifiers, and the complete `0x52/0x53/0x55` payload
depend on string converters and bundled assets; framing, string limits, and
the final mode are confirmed.

### 16. Complete Runtime Flow

```text
function initialize_aio():
    endpoint = discover_aio(all family identity tables)
    family = endpoint.family
    pid = endpoint.product_id

    if family in [S750, S5F9, S7R7, S452Mx]:
        initialize fixed 65-byte EC transport
        select family lock and response-filter policy

    query family device info and status

    if family == S750:
        query [EC, D0] support data
        query MCU firmware [EC, 82]

        if pid in [0x1988, 0x1A60]:
            query PLC firmware [EC, AF]

        query display status [EC, DC]
        query pump sensors [EC, 99]

        if pid in [0x1988, 0x1A60]:
            query fan RPM [EC, A0]
            query fan-hub duty [EC, A1]

    if family == S5F9:
        query display status [EC, DC]
        query pump sensors [EC, 99]

    publish only operations whose family serializer and parser are known
```

```text
function apply_aio_fan_values(pump, fan, fan_hub):
    lock the family for the complete read-modify-write sequence
    set_pump_fan(pump, fan, current_pid)

    if current family is old-layout S750:
        set_fan_hub_config(fan_hub)
```

### 17. Unresolved Values

| Branch | Unresolved part |
| --- | --- |
| I829Ex/S452 command `42` | Lower-level USB/HID/ISA packet |
| S5F9/S7R7 status write | Two reserved/uninitialized bytes in the complete `0x5C` serializer |
| `EC F1` | Complete counter offsets and framework field names |
| `EC 7F` | Chunk layout and completion event |
| `EC 52/53/55` | Layout/text/banner payload and glyph encoding |
| Dispatch `27` | No common semantics; value is family-specific |
| Retail model mapping | Mapping of confirmed USB PIDs to retail names |

---

## Module 14. Motherboard HAL: SMBus, EC 3572, and USB Controllers

### 1. Backends

The motherboard HAL uses several independent transports:

| Backend | Purpose |
| --- | --- |
| Intel/NCT host registers | SMBus through the discovered Super-I/O base port |
| AMD SB800-compatible host registers | SMBus through base port `0x0B20` |
| EC 3572 indexed layer | Common register scheme over Intel or AMD SMBus |
| ST9615/STL452 | 65-byte USB transport |
| Aura36/Aura50 | Separate USB controller objects |
| BIOS lighting switches | Separate ACPI/COM setter |

The Windows backend loads these AsIO3 operations:

```text
ASIO_Open
ASIO_ReadMSR
ASIO_WriteMSR
ASIO_InPortB
ASIO_OutPortB
ASIO_InPortD
ASIO_OutPortD
ASIO_MapMem
ASIO_UnmapMem
```

### 2. Serialization Boundaries

Identified global/controller locks:

```text
Global\ASUS_ISABUS_MUTEX
Global\ASUS_ATK_ACCESS_MUTEX
Global\Access_SMBUS.HTP.Method
Global\Access_ISABUS.HTP.Method
Global\ASUS_SIO_MUTEX
Global\asusaurausb
Aura50_MUTEX_<instance>
ST9615_MUTEX_<instance>
STL452_MUTEX_<instance>
```

Indexed-register selection and the following data operation run under one bus
lock. Host-controller preparation, polling, and cleanup are also part of this
critical section. Each USB controller has a separate lock.

### 3. SMBus Backend Selection

```text
if platform is Intel:
    base = discover_nct_base_port()
    bus = NCTSmbus(base)
else:
    bus = AmdSbSmbus(base = 0x0B20)

controller = Ec3572(bus)
```

The Intel base port is read through Super-I/O configuration space:

```text
outb(0x2E, 0x87)
outb(0x2E, 0x87)

outb(0x2E, 0x07)
outb(0x2F, 0x0B)

outb(0x2E, 0x62)
high = inb(0x2F)

outb(0x2E, 0x63)
low = inb(0x2F)

outb(0x2E, 0xAA)
base = (high << 8) | low
```

Logical device `0x0B` is selected before reading base registers `0x62/0x63`.

### 4. Intel/NCT host-register protocol

`B` is the discovered base port.

Busy polling:

```text
repeat at most 4000 times:
    status = inb(B + 0x0E)
    if (status & 0x04) == 0:
        transaction is no longer busy
        break
```

Family preparation runs before each operation, followed by cleanup on completion.

#### Write byte

```text
outb(B + 0x04, 0x40)
outb(B + 0x00, data)
outb(B + 0x05, device)
outb(B + 0x03, command)
outb(B + 0x02, 0x08)
outb(B + 0x04, 0x80)
poll busy
```

#### Read byte

```text
outb(B + 0x04, 0x40)
outb(B + 0x05, device)
outb(B + 0x03, command)
outb(B + 0x02, 0x00)
outb(B + 0x04, 0x80)
poll busy
result = inb(B + 0x00)
```

#### Write word

```text
outb(B + 0x04, 0x40)
outb(B + 0x00, high_byte(value))
outb(B + 0x00, low_byte(value))
outb(B + 0x05, device)
outb(B + 0x03, command)
outb(B + 0x02, 0x09)
outb(B + 0x04, 0x80)
poll busy
```

#### Read word

```text
outb(B + 0x04, 0x40)
outb(B + 0x05, device)
outb(B + 0x03, command)
outb(B + 0x02, 0x01)
outb(B + 0x04, 0x80)
poll busy

first  = inb(B + 0x00)
second = inb(B + 0x00)
result = second | (first << 8)
```

#### Block operations

| Operation | Protocol | Data path |
| --- | ---: | --- |
| Read block | `0x02` | Family block-read helper after start |
| Write block | `0x0A` | `B+0x01 = length`, payload written sequentially through `B+0x00` |

`device` is passed to the host registers in the caller's representation. This
layer performs no automatic conversion between 7-bit and 8-bit SMBus addresses.

### 5. AMD SB800-compatible host-register protocol

Base:

```text
B = 0x0B20
```

| Operation | Host-register sequence |
| --- | --- |
| Write byte | `B+4=device`, `B+3=command`, `B+5=data`, protocol `0x08` |
| Read byte | `B+4=device+1`, `B+3=command`, protocol `0x08`, result `B+5` |
| Write word | `B+4=device`, `B+3=command`, `B+6=low`, `B+5=high`, protocol `0x0C` |
| Read word | `B+4=device+1`, `B+3=command`, protocol `0x0C`, low=`B+6`, high=`B+5` |
| Read block | Protocol `0x14`, payload bytes from `B+7` |
| Write block | Family streaming helper |

Block polling is bounded:

```text
0x8000 iterations
```

The completion path checks these status masks:

```text
0x9E
0x82
0x1C
```

The meanings of individual bits within these masks are not separated by the identified helper.

### 6. EC 3572 indexed register protocol

An operation on a logical 16-bit register consists of two SMBus transactions.

First, the register is selected:

```text
write_word(
    device,
    command = 0x00,
    value = logical_register | 0x8000
)
```

Then the data command is performed:

| Operation | Command |
| --- | ---: |
| Read byte | `0x81` |
| Write byte | `0x01` |
| Read word | `0x82` |
| Write word | `0x02` |

```text
function ec3572_read_byte(device, register):
    lock bus mutex, timeout 30000 ms
    require write_word(device, 0x00, register | 0x8000)
    value = read_byte(device, 0x81)
    unlock bus mutex
    return value
```

```text
function ec3572_write_byte(device, register, value):
    lock bus mutex, timeout 30000 ms
    require write_word(device, 0x00, register | 0x8000)
    require write_byte(device, 0x01, value)
    unlock bus mutex
```

The register-selection lock must not be released between the two operations.

### 7. Discovering the Master and Child ECs

Master candidates:

```text
0x80
0x9C
```

```text
function discover_ec3572_chain():
    master = none

    for address in [0x80, 0x9C]:
        ok, signature = ec3572_read_byte(address, 0x00C1)
        if ok and signature != 0:
            master = address

    require master exists
    controllers = [master]

    for register in 0x00AA..0x00AD:
        ok, child = ec3572_read_byte(master, register)

        if ok and child != 0:
            child_ok, signature = ec3572_read_byte(child, 0x00C1)
            if child_ok and signature != 0:
                controllers.append(child)

    return controllers
```

`0x80`, `0x9C`, and the values of registers `0x00AA..0x00AD` are retained in
the raw representation used by the EC wrapper.

### 8. USB motherboard controllers

USB enumeration requires:

```text
Vendor ID = 0x0B05
```

Supported Product IDs:

```text
0x1BED 0x1AA6 0x18F3 0x1939 0x19AF
0x1867 0x1872 0x18A3 0x18A5 0x18B8 0x18BB
0x1A21 0x1A99
```

Dispatch:

| Product ID | Controller |
| ---: | --- |
| `0x1867` | ST9615 |
| `0x1872`, `0x18A3`, `0x18A5`, `0x18B8`, `0x18BB` | ST9615 with default mode |
| `0x1A21`, `0x1A99` | STL452 |
| `0x18F3`, `0x1939`, `0x19AF`, `0x1AA6`, `0x1BED` | Aura36/Aura50 family |

Separate route subset:

```text
0B05:1AA6
0B05:18F3
0B05:1939
0B05:19AF
```

### 9. ST9615 probe

One exchange runs under the controller mutex:

```text
request = zero_buffer(65)
request[0..1] = [EC, B0]
require usb_write(request, 65)

response = zero_buffer(65)
response[0..3] = [00, 30, 00, 00]
require usb_read(response, 65)
```

Probe:

```text
deadline = now + 1000 ms

while now < deadline:
    response = st9615_exchange()

    if response[1] == 0x30:
        strips = decode_strip_mask(response[7])
        if strips != 0:
            return supported

    sleep(100 ms)

return unsupported
```

Strip count:

| `response[7]` | Strips |
| ---: | ---: |
| `0x01` | `1` |
| `0x03` | `2` |
| `0x07` | `3` |
| `0x0F` | `4` |
| Other | `0` |

### 10. 6K75 status exchanges

#### Command `0xC1`

```text
little-endian command word = 0xC1EC
request prefix = EC C1
poll deadline = 2000 ms
poll interval = 30 ms
accept when response[1] == 0x41
result = response[2]
```

#### Command `0x83`

```text
little-endian command word = 0x83EC
request prefix = EC 83
poll deadline = 2000 ms
poll interval = 30 ms
accept when response[1] == 0x03
result = response[5]
```

The UI meanings of the two returned values are unresolved.

### 11. BIOS lighting switches

Two logical operations:

```text
SetBiosOnOff(enabled)
SetBiosStandbyOnOff(enabled)
```

Both are serialized through:

```text
Global\asusaurausb
```

The standby write first checks this support item:

```text
0x13060044
```

Both branches call one lower-level setter with these arguments:

```text
enabled
1
```

The lower-level ACPI/COM payload is not exposed in this HAL.

### 12. Complete Discovery Algorithm

```text
function initialize_motherboard_hal(platform):
    if platform exposes supported kernel SMBus adapter:
        bus = kernel SMBus adapter
    else if platform is Intel:
        base = discover_nct_base_port()
        bus = NCT host-register backend(base)
    else:
        bus = AMD host-register backend(0x0B20)

    under one bus lock:
        controllers = discover_ec3572_chain()

    for each ASUS USB interface:
        if VID:PID is in motherboard USB table:
            create the matching ST9615, STL452 or Aura36/Aura50 controller

    for ST9615:
        require successful 0xB0/0x30 probe
        derive strip count from response[7]

    return independent SMBus and USB capabilities
```

The kernel SMBus/I²C transport replaces direct AsIO3 port access. Indexed-register
selection and command values are preserved. The raw `device` byte is converted
to a 7-bit address only inside the selected transport backend and only after
checking which address representation that backend accepts.

### 13. Unresolved Values

| Branch | Unresolved part |
| --- | --- |
| Intel/NCT direct host access | Complete prepare/cleanup sequences |
| AMD completion status | Semantics of individual bits in masks `0x9E/0x82/0x1C` |
| AMD write block | Complete streaming sequence |
| Aura36/Aura50/STL452 | Effect/write payloads in this motherboard HAL branch |
| `EC C1` / `EC 83` | Meaning of the returned status values |
| BIOS lighting | Lower-level ACPI/COM payload |

---

## Module 15. DRAM HAL: CTI SMBus, Discovery, and RGB Encoders

### 1. CTI transport

The DRAM HAL uses the CTI SMBus driver:

```text
device  = \\.\CTIAIO
service = CTIAIO
```

Each exported SMBus operation passes a packed input of exactly `12 bytes`.

| Offset | Size | Field |
| ---: | ---: | --- |
| `0` | `1` | Controller/bus index |
| `1` | `1` | Device/address argument |
| `2` | `1` | SMBus command/register |
| `3..10` | `8` | Scalar value or userspace pointer |
| `11` | `1` | Block length |

The structure is packed: there is no padding before the 64-bit field at offset `3`.

### 2. CTI IOCTL ABI

| Operation | IOCTL | Input bytes | Output bytes | Result |
| --- | ---: | ---: | ---: | --- |
| `ReadSmbType` | `0x80502140` | `12` | `8` | Low byte output |
| `Read_SMB_Quick` | `0x80502144` | `12` | `0` | Boolean transport result |
| `Read_SMB_Byte` | `0x80502148` | `12` | `8` | Low byte output |
| `Write_SMB_Byte` | `0x8050214C` | `12` | `0` | Boolean transport result |
| `Read_SMB_Word` | `0x80502150` | `12` | `8` | Low word output |
| `Write_SMB_Word` | `0x80502154` | `12` | `0` | Boolean transport result |
| `Read_SMB_Block` | `0x80502158` | `12` | `0` | Driver writes through pointer at input `3..10` |
| `Write_SMB_Block` | `0x8050215C` | `12` | `0` | Driver reads through pointer at input `3..10` |
| `SMB_Process_Call` | `0x80502164` | `12` | `0` | Boolean transport result |

```text
function cti_request(ioctl, controller, device, command, value_or_pointer, length):
    input = packed_zero_buffer(12)
    input[0] = controller
    input[1] = device
    input[2] = command
    write_u64_unaligned_le(input[3..11], value_or_pointer)
    input[11] = length

    return DeviceIoControl(ioctl, input)
```

Block calls use a userspace pointer in the input structure rather than an inline
payload. This ABI cannot be passed through a generic ioctl wrapper that
copies only 12 bytes and does not preserve access to the pointed-to buffer.

`InitializeSMB`:

```text
open/initialize CTIAIO
bus_type = ReadSmbType()
success = transport succeeded and bus_type != 0
```

The CTI exports do not return a separate device-status byte.

### 3. Bus type

| `ReadSmbType()` | HAL behavior |
| ---: | --- |
| `1` | Block write enabled |
| `4` | Block write enabled |
| `3` | Byte write with mandatory readback/retry |
| Other nonzero | Byte-by-byte write without type-3 readback |
| `0` | Initialization failure |

### 4. SPD/DDR probe

Eight SPD slots are probed:

```text
for slot in 0..7:
    raw = u8(2 * slot - 96)
    spd_device = raw >> 1
```

Resulting addresses:

```text
0x50 0x51 0x52 0x53 0x54 0x55 0x56 0x57
```

The DDR5 path is selected if at least one slot meets one of these conditions:

```text
read_byte(controller, spd_device, 0x82) == 0x12
or
read_byte(controller, spd_device, 0x00) == 0x51
```

Other scan branches use raw tables:

```text
40 42 44 46 48 4A 4C 4E
72 74 76 78 7A 7C 7E 80
E0 E2 E4 E6 E8 EA EC EE
A0 A2 A4 A6 A8 AA AA AA
```

Some callers apply `>> 1`; others use the raw byte when constructing the device
record. The table is selected together with the specific scan branch.

### 5. Controller fingerprint

Primary probe branch:

```text
write_word(controller, device, command = 0, value = 0x4000)
chip_id = read_byte(controller, device, command = 0x81)
```

Another branch selects the index:

```text
0xF01C
```

Confirmed chip IDs:

```text
0x35
0x68
0x77
```

### 6. DDR5 Topology for Chip `0x68`

```text
select index 0xF211
a = read command 0x81

select index 0xF214
b = read command 0x81

topology_index = ((a >> 4) & 0x03) | (2 * (b & 0x02))
```

The SPD address is then selected:

```text
write_byte(controller, device = 0x36, command = 0, value = 0)
spd = spd_address_table[topology_index]

if read_byte(controller, spd, command = 0x02) == 0x0C:
    write_byte(controller, device = 0x37, command = 0, value = 0)

    manufacturer =
        (read_byte(controller, spd, 0x40) << 8)
        | read_byte(controller, spd, 0x41)

write_byte(controller, device = 0x36, command = 0, value = 0)
```

These manufacturer IDs are handled separately:

```text
0x04CD
0x0898
```

After the manufacturer probe, the original device receives index `0x80F9`.
A read through command `0x81` participates in the address-collision check. For
other manufacturers, a readback byte matching the raw module address excludes
the record from the device list.

### 7. Micron Signature and Discovery Records

Micron/ENE signature branch:

```text
select index 0x1030
read command 0x81 three times
require bytes == [4D, 69, 63]   // "Mic"
```

When the backend kind matches:

```text
3
```

Firmware information:

| Backend | Start index | Read |
| ---: | ---: | --- |
| `1` | `0xE020` | `11` sequential reads of command `0x81` |
| `0`, `4` | `0x8020` | `11` sequential reads of command `0x81` |

Record layouts:

| Record | Size | Fields |
| --- | ---: | --- |
| Firmware record | `18 bytes` | Last two bytes: raw module address, controller index |
| Discovery cache | `4 bytes` | Controller index, raw address, backend kind, slot/aux index |

The registry cache is used as an initial scan hint; the device is verified again
with a hardware request.

### 8. RGB Encoder Selection

| Device-record `kind` | Encoder |
| ---: | --- |
| `0` or other default | ASUS |
| `1` | ENE |
| `2`, `3` | Micron |

`SetEffect` uses the default speed/direction from the effect descriptor.
`SetEffectOptSpeed` passes selected values after the calling branch validates
the direction.

An input color entry contains at least four bytes. The first three are
serialized to hardware:

```text
R, G, B
```

### 9. ASUS encoder

Color data is serialized as a flat RGB stream.

| Chip/effect | Color register | Maximum number of entries |
| --- | ---: | ---: |
| Chip `0x35`, effect `0` | `0x8000` | `5` |
| Chip `0x35`, effect `!= 0` | `0x8010` | `5` |
| Other chip, effect `0` | `0x8100` | Controller field, default `32` |
| Other chip, effect `!= 0` | `0x8160` | Controller field, default `32` |

Settings:

```text
register = 0x8020
length = 16
```

| Offset | Value |
| ---: | --- |
| `0` | `1` if effect `== 0`, otherwise `0` |
| `1` | `5` if effect `== 0xFF`, otherwise effect |
| `2` | Speed normalization |
| `3` | Direction |
| `15` | `1` |

Speed normalization:

```text
if speed in [0, 1, 2, 0xFE, 0xFF]:
    settings[2] = speed
else:
    settings[2] = 0
```

The remaining settings bytes are preserved from the firmware/cache template
rather than zeroed unconditionally.

### 10. ENE encoder

Color registers:

| Effect | Register |
| --- | ---: |
| `0` | `0xE100` |
| Not `0` | `0xE300` |

Settings block:

```text
write register 0xE020, length 4:
    byte 0 = 1 if effect == 0 else 0
    byte 1 = 5 if effect == 0xFF else effect
    byte 2 = normalized speed
    byte 3 = direction

write register 0xE02F, length 1:
    byte 0 = 1
```

Speed is normalized using the same list:

```text
0, 1, 2, 0xFE, 0xFF
```

### 11. Micron encoder

Confirmed registers:

| Register | Purpose in the identified branch |
| ---: | --- |
| `0x82ED` | Effect metadata, `4 bytes` |
| `0x82F1` | Colour/effect state, `6 bytes` |
| `0x8300` | Red channel bank, `8 bytes` |
| `0x8340` | Green channel bank, `8 bytes` |
| `0x8380` | Blue channel bank, `8 bytes` |
| `0x82F0` | Busy/status polling |
| `0x820F` | Control register |
| `0x82EF` | Control register |
| `0x83E0` | Control register |
| `0x83F0` | Control register |

For effect `1`:

```text
metadata at 0x82ED:
    byte 0..2 = first RGB triplet
    byte 3    = 6

repeat at most 1000 times:
    busy = read register 0x82F0
    if busy == 0:
        break
    sleep(1 ms)

split up to 8 colors into:
    red[8]   -> 0x8300
    green[8] -> 0x8340
    blue[8]  -> 0x8380
```

Other Micron effects also use `0x82F1`, `0x820F`, `0x82EF`,
`0x83E0`, and `0x83F0`. The complete payload table by effect ID was not recovered.

### 12. Indexed block writer

Before writing, the logical register is selected:

```text
device = raw_address >> 1
write_word(controller, device, command = 0, value = register)
```

Then:

```text
function write_indexed_block(controller, raw_address, register, data, bus_type):
    require len(data) >= 1

    device = raw_address >> 1
    require write_word(
        controller,
        device,
        command = 0,
        value = register)

    if len(data) == 1:
        return write_byte(
            controller,
            device,
            command = 1,
            value = data[0])

    if len(data) == 2:
        value = (data[0] << 8) | data[1]
        return write_word(
            controller,
            device,
            command = 2,
            value)

    if bus_type in [1, 4]:
        for chunk in chunks(data, maximum = 24):
            require write_block(
                controller,
                device,
                command = 3,
                pointer = chunk,
                length = len(chunk))
        return success

    for each byte in data:
        require write_byte(
            controller,
            device,
            command = 1,
            value = byte)
```

The register address for subsequent chunks/bytes is advanced by the internal
controller auto-increment path.

For bus type `3`, a byte-write operation is verified by reading:

```text
for attempt in 1..5:
    select the same register
    write bytes through command 1

    select the same register again
    read each byte through command 0x81

    if readback == source:
        return success

return failure
```

### 13. LED-count query

Start register:

| Backend | Register |
| --- | ---: |
| ASUS/default | `0x80A1` |
| ENE | `0xE0A1` |
| Micron kinds `2/3` | Not read; helper returns `8` |

ASUS/ENE:

```text
repeat complete query at most 2 times on transport error:
    select start register
    data = 10 sequential reads through command 0x81

    entry_count = min(data[0], 4)
    led_count = sum(data[1 .. 1 + entry_count])
    return led_count
```

### 14. Complete Algorithm

```text
function discover_dram():
    require InitializeSMB()
    bus_type = ReadSmbType()

    candidates = scan SPD slots 0x50..0x57
    choose DDR generation branch from commands 0x82 and 0x00

    for each controller/address candidate:
        read chip ID through indexed command 0x81

        if chip ID == 0x68:
            resolve topology and SPD manufacturer

        probe "Mic" signature and firmware record
        assign backend kind
        validate cached record against hardware

        led_count = query_led_count(kind)
        retain controller, raw address, kind, chip ID and led_count
```

```text
function set_dram_effect(device, effect, colors, speed, direction):
    validate effect inputs against the selected encoder
    limit colors to the encoder/device maximum

    if device.kind is ASUS/default:
        write ASUS RGB block
        update and write 16-byte settings block at 0x8020

    if device.kind is ENE:
        write ENE RGB block
        write 0xE020 settings
        write 0xE02F commit byte

    if device.kind is Micron:
        use Micron effect-specific register sequence

    propagate transport or readback failure
```

### 15. Unresolved Values

| Branch | Unresolved part |
| --- | --- |
| Raw address tables | Complete purpose of each scan branch |
| Direction validation | Numeric limit from the upper effect descriptor |
| ASUS settings | Semantics of template bytes `4..14` |
| Micron | Complete payload for all effect IDs |
| Registers `0x820F/0x82EF/0x83E0/0x83F0` | Bit-level semantics |
| Registry discovery cache | Complete key/value schema |

---

## Module 16. M.2 and External-Storage RGB

### 1. Backend routing

| Device family | HAL transport |
| --- | --- |
| Patriot Viper M.2 Gen4 | `VSCmiddlex64` native NVMe/vendor transport |
| Patriot Viper M.2 Gen3 | `pcie_dll_x64` command `5012` |
| ENE EHD M.2 | MAXIO, SMI NVMe, Inbox NVMe, or Realtek Inbox NVMe |
| ENE/JMicron enclosure | JMicron I²C-over-SCSI DLL |
| ASMedia enclosure | ASMedia USB/PCIe vendor library |
| WD_BLACK D50 | WinUSB vendor-control registers |
| WD_BLACK AN1500 | NVMe pass-through |
| WD P40 | SCSI pass-through register protocol |

The same logical `effect/colors/speed` fields are serialized separately for
each backend.

### 2. Patriot Viper M.2

#### 2.1. Physical-drive discovery

```text
for index in 0..31:
    path = "\\\\.\\PhysicalDrive" + index
    open path for read/write

    response = DeviceIoControl(
        code = 0x4D014,
        input/output SCSI pass-through structure = 96 bytes)

    retain candidate only if bus string begins with "NVMe"
```

#### Gen4

```text
model == "Viper VPR400"

request word = 0x00E0
request = [E0, 00, FF]
MID_ReadRGB(index, request, length = 2)
sleep(10 ms)

for attempt in 1..3:
    request[0..1] = [00, 00]
    request[2] = FF

    if MID_ReadRGB(index, request, 2) == 1
       and request high byte == 0xA0:
        accept device
```

#### Gen3

Accepted model strings:

```text
Viper M.2 VPR100
PCIe SSD
```

Probe:

```text
Vuc_Identify_5012(index, 3, 1, selector, identify4096, 4096)
Handshake(index, 3, 1, 0, 5012)
require firmware-name prefix == [0x45, 0x43]   // "EC"

LED_Para_Read request begins with 0xE0 and marker 0xFF
retry at most 3 times

response high byte == A0 -> accept
response high byte == 01 -> reject candidate immediately
```

Discovered device:

| Field | Value |
| --- | --- |
| Logical LEDs | `5` |
| Layout | `5 × 1` |
| Model label | `PATRIOT M.2 SSD` |

#### 2.2. Gen4 transport selection

For `\\.\PHYSICALDRIVE<n>`:

```text
DeviceIoControl(IOCTL_STORAGE_QUERY_PROPERTY = 0x2D1400)
input length  = 12
output length = 40
```

| Query result | Transport |
| ---: | --- |
| `17` | Type `2`, native NVMe protocol |
| `7` | Perform SCSI inquiry and select bridge type `0` or `1` |
| Other | Type `255`, reject |

#### 2.3. Gen4 RGB vendor commands

Write:

```text
function MID_WriteRGB(drive, data, length):
    require length <= 0xFF

    payload = zero_buffer(4096)
    payload[0..length] = data

    command = zero_buffer(64)
    command[0] = 0xE5
    command[4] = 6
    command[5] = length
    command[8..16] = ASCII "GRITINNO"

    send_native_nvme(write, command, payload)
```

Read accepts `[selector, response]` pairs:

```text
function MID_ReadRGB(drive, pairs, length):
    require length is even

    for offset in range(0, length, 2):
        command = zero_buffer(64)
        command[0] = 0xE6
        command[4] = 6
        command[5] = pairs[offset]
        command[8..16] = zero

        response4096 = send_native_nvme(read, command)
        pairs[offset + 1] = response4096[0]
```

#### 2.4. Gen4 native NVMe envelope

IOCTL:

```text
0x2DD3C0
```

Outer buffer:

| Offset | Value |
| ---: | ---: |
| `0` | `1` |
| `4` | `84` |
| `8` | `3` |
| `12` | `0x80000000` |
| `24` | `64` |
| `28` | `0` |
| `32` | `4096` for write, otherwise `0` |
| `36` | `4096` for read, otherwise `0` |
| `40` | `10` |
| `44` | `144` |
| `48` | `144` |
| `52` | `144` |
| `56` | `1` |
| `80..143` | 64-byte embedded command |
| `144..4239` | 4096-byte data |

Buffer/IOCTL length:

| Operation | Length |
| --- | ---: |
| Read/write | `4240` |
| Command only | `144` |

Read copies `outer[144..4240]` into the response payload. The identified
transport checks the `DeviceIoControl` boolean, but not a separate protocol status inside
outer response.

#### 2.5. Gen3 transport

Gen3 uses the 512-byte `Command_5012`.

```text
if handshake_flag == 1:
    Handshake(instance, 3, 1, 0, 5012)

read:
    execute direction=0, length=512
    execute separate receive/parse

write:
    execute direction=1, length=512
```

Return:

```text
0          -> success
0xFFFFFFFF -> error
```

#### 2.6. Patriot effects

| Effect | ID | Color | Speed |
| --- | ---: | --- | --- |
| Manual | `0` | Custom | No |
| Static | `1` | Custom | No |
| Breathing | `2` | Custom | Yes |
| Strobing | `3` | Custom | Yes |
| Color cycle | `4` | Firmware | Yes |
| Default | `255` | Firmware | No |

One input color record:

```text
R G B unused
```

Manual and Static:

```text
packet[0] = 0x14

for led in 0..4:
    packet[1 + 4*led] = 0x17 + led
    packet[2 + 4*led] = input[4*led + 0]
    packet[3 + 4*led] = input[4*led + 1]
    packet[4 + 4*led] = input[4*led + 2]
```

Breathing:

```text
packet[0] = 0x18

for led in 0..4:
    packet[1 + 4*led] = 0x21 + led
    packet[2 + 4*led] = input[4*led + 0]
    packet[3 + 4*led] = input[4*led + 1]
    packet[4 + 4*led] = input[4*led + 2]

packet[21..25] = [03, 22, 1E, 00]
```

Strobing:

```text
packet[0] = 0x18
same five RGB records as Breathing
packet[21..25] = [03, 23, 28, 00]
```

Firmware effects:

```text
Color cycle: [04, 03, 24, 20, 00]
Default:     [04, 01, 01, 00, 00]
```

Transport:

```text
Gen3:
    zero-pad to 512 bytes
    LED_Para_Write(instance, 3, packet)

Gen4:
    logical_length = packet[0]
    MID_WriteRGB(instance, packet + 1, logical_length)
```

#### 2.7. Patriot speed writes

| Effect | Packet bytes `0..3` | `packet[4]` |
| ---: | --- | --- |
| `2` | `04 03 22 1E` | `(input % 0x1608) / 0x1E` |
| `3` | `04 03 23 28` | `(input % 0x07D0) / 0x28` |
| `4` | `04 03 24 20` | `floor((input % 0x1F40) / 31.25)` |

```text
Gen3 -> write complete padded packet
Gen4 -> MID_WriteRGB(packet + 1, length = 4)
```

The speed builder performs the write but then always returns
`0x80004005`. This HRESULT does not represent the wire-transfer result.

### 3. ENE EHD M.2

#### 3.1. Backend Classes and Identity

```text
EHDCtrl_Maxio
EHDCtrl_SMI_NVMe
EHDCtrl_Inbox_NVMe
EHDCtrlRealTekInboxNVMe
```

Confirmed device-identity prefixes:

```text
SCSI\Disk&Ven_NVMe&Prod_SMI_2263XT\
SCSI\Disk&Ven_NVMe&Prod_SMI2263Hynix\
SCSI\Disk&Ven_NVMe&Prod_SMI2267AB\
SCSI\Disk&Ven_NVMe&Prod_KLEVV_CRAS_C700\
```

#### 3.2. MAXIO effect writer

```text
function maxio_set_effect(
    colour_register,
    colour_buffer24,
    effect_record4,
    previous_effect_id):

    write_register(colour_register, colour_buffer24, 24)

    new_effect_id = effect_record4[1]

    if previous_effect_id != 0 or new_effect_id != 0:
        write_register(0x8020, effect_record4, 4)
        write_register(0x802F, [01], 1)

    previous_effect_id = new_effect_id
```

The four effect bytes are sent without reordering. `colour_register` comes
from the device-specific caller and is not one common constant.

#### 3.3. MAXIO register-write envelope

Inner payload:

```text
require payload_length <= 0xFF
require 4 + payload_length <= 4096

inner = zero_buffer(4096)
inner[0] = 0x05
inner[1] = register >> 8
inner[2] = register & 0xFF
inner[3] = payload_length
inner[4 .. 4 + payload_length] = payload
```

Outer SRB control buffer:

| Offset | Size | Value |
| ---: | ---: | ---: |
| `0` | `4` | `28` |
| `4` | `8` | ASCII `FIRMWARE` |
| `12` | `4` | `30` |
| `16` | `4` | `1771392` / `0x001B0780` |
| `20` | `4` | Return code |
| `24` | `4` | `4148` |
| `28` | `4` | `1` |
| `32` | `4` | `24` |
| `36` | `4` | `2` |
| `40` | `4` | `1` |
| `44` | `4` | `56` |
| `48` | `4` | `4120` |
| `56` | `4` | `1` |
| `60` | `4` | `24` |
| `64` | `8` | `2188469760` / `0x82740000` |
| `72` | `8` | `4096` |
| `80` | `4096` | Inner payload |

```text
DeviceIoControl(
    physical_drive,
    code = 0x4D008,
    input = outer,
    input_length = 0x1050,
    output = outer,
    output_length = 0x1050)

require ioctl success
require read_u32_le(outer[20..24]) == 0
```

#### 3.4. MAXIO transport library

C exports:

```text
MKLib_Initialize() -> bool
MKLib_PROC_GetMKDevice() -> count
MKLib_Identify(instance, identify4096) -> bool
MKLib_SYS_EneRgbMcuCmdWrite(instance, buffer4096) -> bool
MKLib_SYS_EneRgbMcuCmdRead(instance, buffer4096) -> bool
```

MCU exchange:

```text
query NVMe log page 0xC6, length 0x400

native NVMe:
    send 4096-byte firmware-download vendor command

USB bridge:
    VC_Bridge_FirmwareImageDownloadCmd(instance, buffer, 4096, 0)

read result through NVMe log page 0xC7, length 0x400
```

Native enumeration stores `\\.\PHYSICALDRIVE<n>`. USB enumeration
stores the device path and bridge-vendor nibble. The complete native
firmware-download command/CDB for this alternate library was not recovered.

### 4. JMicron, ASMedia, and Realtek Enclosures

#### 4.1. Routing

JMicron hardware ID:

```text
VID_152D
PID_0578
```

The loaded libraries provide:

```text
JM_GetSDKVersion
JM_GetDeviceList
JM_I2CWrite
JM_I2CRead

AsmtUSBLib_Function_vScanUSBPort
AsmtUSBLib_CloseDev
AsmtUSBLib_ENE_LED_CTRL
AsmtUSBLib_PCIE_Init
AsmtUSBLib_PCIE_Scan
AsmtUSBLib_PCIE_UnloadDriver
AsmtUSBlib_PCIE_ENE_LED_CTRL
```

The exact ASMedia LED payload is not exposed in the examined material.

#### 4.2. JMicron DLL ABI

```text
JM_GetSDKVersion(version_out)
JM_GetDeviceList(char *paths[16], int *count)
JM_I2CWrite(device_path, register_u16, data, length_u8)
JM_I2CRead(device_path, register_u16, data, length_u8)
```

SDK version:

```text
v1.0.0.1_BETA0
```

`JM_GetDeviceList`:

```text
lock "JMMaintrunkAcess", timeout 8000 ms
clear all 16 caller path buffers
enumerate candidates
retain only entries whose internal chip-type probe is nonzero
```

The HAL limits the usable I²C payload:

```text
8 bytes
```

#### 4.3. JMicron 12-byte command header

| Byte | Read | Write |
| ---: | ---: | ---: |
| `0` | `FF` | `FF` |
| `1` | `04` | `04` |
| `2` | `C3` | `C2` |
| `3` | `4A` | `4A` |
| `4` | `4D` | `4D` |
| `5` | `CE` | `CE` |
| `6` | Register high | Register high |
| `7` | Register low | Register low |
| `8..11` | `length_u8` encoded as 32-bit value | Same |

Read:

```text
SCSI helper direction = 1
response data buffer = 16 bytes
copy requested length bytes to caller
```

Write:

```text
copy caller data into 16-byte data buffer
SCSI helper direction = 0
```

#### 4.4. JMicron discovery

```text
filter PnP tree by VID_152D and PID_0578
match resulting device strings against JM_GetDeviceList paths

response = JM_I2CRead(path, register = 0x1020, length = 8)
reported = response[2]

if reported == 0 or reported > 8:
    led_count = 8
else:
    led_count = reported
```

#### 4.5. JMicron chunked write

```text
function jm_write_chunked(path, register, data):
    while len(data) >= 8:
        JM_I2CWrite(path, register, data[0..8], length = 8)
        register += 8
        data = data[8..]

    if data is not empty:
        final = zero_buffer(8)
        final[0..len(data)] = data
        JM_I2CWrite(path, register, final, length = 8)
```

The final partial block is always sent with length `8`.

Effect:

```text
write_chunked(colour_register, colour_buffer, 24)

effect = zero_buffer(16)
effect[0..4] = effect_record[0..4]
effect[15] = 1
write_chunked(0x8020, effect, 16)
```

Separate setter:

```text
register = 0x80F1
payload = [00, caller_byte, 00, 00, 00, 00, 00, 00]
```

The purpose of `caller_byte` is unresolved.

#### 4.6. Realtek Inbox route

Confirmed logical helpers:

```text
I2C_Init
I2C_Read
I2C_Multi_Read
I2C_Write
I2C_Multi_Write
GPIO mux selection
```

Open:

```text
OpenDisk
write-unlock
I2C_Init(
    channel = 0,
    device = 1,
    flags = 0,
    register = 0x0067,
    value = 0x09,
    length = 0x0A)
```

Register multi-write uses device address:

```text
0x67
```

The lower-level Realtek SPTI CDB was not recovered.

### 5. WD_BLACK D50

#### 5.1. WinUSB discovery

Controller lock:

```text
Global\ENE_QSI_Loki_MUTEX
```

Each SetupAPI path is opened:

```text
CreateFile(
    GENERIC_READ | GENERIC_WRITE,
    FILE_SHARE_READ | FILE_SHARE_WRITE,
    OPEN_EXISTING,
    FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OVERLAPPED)

WinUsb_Initialize(file)
```

The interface class GUID from the identified code was not carried into the numeric table.

Vendor-control IN query:

| Setup field | Scan | GetDevInfo |
| --- | ---: | ---: |
| RequestType | `0xC0` | `0xC0` |
| Request | `0x81` | `0x81` |
| Value | `0x0000` | `0x0000` |
| Index | `0xB500` | `0xB500` |
| Length | `5` | `6` |

Signature:

```text
target = [70, 52, 04, 01, 02]
mask   = [FF, FF, 00, FF, 00]

for i in 0..4:
    require (response[i] & mask[i]) == (target[i] & mask[i])
```

Actual behavior:

```text
response[0] == 0x70
response[1] == 0x52
response[2] ignored
response[3] == 0x01
response[4] ignored
```

`GetDevInfo` returns and formats six raw bytes without a separate status
field.

#### 5.2. D50 register write

```text
function d50_write_regs(address32, data):
    while data is not empty:
        chunk = first min(len(data), 4096) bytes

        setup.RequestType = 0x40
        setup.Request = 0x80
        setup.Value = high16(address32)
        setup.Index = low16(address32)
        setup.Length = len(chunk)

        require WinUsb_ControlTransfer(setup, chunk)
        data = data[len(chunk)..]
```

`address32` is not incremented between chunks.

#### 5.3. D50 effect

```text
colour_address =
    u16(base_address + 3 * per_device_word[device_index])

colour_length = 3 * colour_count
d50_write_regs(colour_address, colour_buffer, colour_length)
```

`base_address` is supplied by the device-specific effect caller.

Settings are sent if:

```text
previous_enable != 0 or effect_record.enable != 0
```

Packet:

```text
settings = zero_buffer(16)
settings[0..4] = little_endian(effect_record.dword0)
settings[15] = 1

RequestType = 0x40
Request = 0x80
Value = 0x0000
Index = 0xE060
Length = 16
Payload = settings
```

After the transfer, the new enable byte is stored locally. Payload acknowledgement
and wire readback are absent.

#### 5.4. D50 Save/Load

Common setup:

```text
RequestType = 0x40
Request = 0x80
Value = 0x0000
Index = 0xE0A0
Length = 1
```

| Operation | Payload |
| --- | ---: |
| SaveSetting | `0xCA` |
| LoadSetting | `0xCE` |

Save returns a transfer failure. Load writes the error to the log, but its outer
return remains `1`.

### 6. WD_BLACK AN1500

#### 6.1. Discovery

Controller lock:

```text
Global\ENE_A0_MUTEX
```

Scan paths:

```text
\\.\SCSI0:
...
\\.\SCSI15:
```

Each path is opened for read/write with share mode `3`.

NVMe Identify query:

```text
IOCTL_STORAGE_QUERY_PROPERTY = 0x2D1400
buffer length = 0x2030
```

Input:

| Offset | Size | Value |
| ---: | ---: | ---: |
| `0` | `8` | `49` |
| `8` | `4` | `3` |
| `12` | `4` | `1` |
| `16` | `4` | `1` |
| `20` | `4` | `0` |
| `24` | `4` | `40` |
| `28` | `4` | `4096` |

Response:

```text
require response.dword[1] == 48

descriptor = response + 8
data_offset = read_u32_le(descriptor[16..20])
data_length = read_u32_le(descriptor[20..24])

require data_offset >= 0x28
require data_length >= 4096
require data_offset + 4096 <= returned buffer length

identify = descriptor[data_offset .. data_offset + 4096]
```

Firmware predicate:

```text
firmware_info[0] == 0x70
firmware_info[1] == 0x50
firmware_info[3] == 0x01
```

`firmware_info[2]` is not checked. Device type:

```text
5
```

#### 6.2. AN1500 NVMe envelope

Buffer:

```text
0x8090 bytes
```

IOCTL:

```text
0x2DD3C0
```

Common outer header:

| Offset | Size | Value |
| ---: | ---: | ---: |
| `0` | `4` | `1` |
| `4` | `4` | `84` |
| `8` | `4` | `3` |
| `12` | `4` | `0x80000000` |
| `24` | `4` | `64` |
| `28` | `4` | `0` |
| `40` | `4` | `30` |
| `44` | `4` | `144` |
| `56` | `4` | `1` |
| `80` | — | Embedded NVMe command |

Write:

```text
outer[32] = 4096
outer[48] = outer[28] + outer[44] = 144
copy internal 4096-byte buffer to outer[144..4240]
```

Read:

```text
outer[36] = 4096
outer[52] = outer[28] + outer[44] = 144
```

Embedded command:

| Offset | Write | Read |
| ---: | ---: | ---: |
| `0` | `0xC7` | `0xE2` |
| `48` | `((phase \| (mode << 8)) << 16) \| 0x01FD` | Same |
| `52` | `0x05C00000` | `0x05C00000` |
| `56` | Current payload length | `mode & 0x0F` when phase is `3`, otherwise `0` |

Response:

```text
require response.dword[4] == 1 or response.dword[4] == 2

save response.dword[16]
save byte-swapped 16-bit halves of response.dword[5]

for read:
    require response.dword[5] == 0
    data_offset = response.dword[13]
    require data_offset + 4096 <= response length
    copy response[data_offset .. data_offset + 4096]
```

#### 6.3. AN1500 indexed write

Register select:

```text
address_command[0] = register >> 8
address_command[1] = register & 0xFF
send_write(mode = 0, phase = 0, payload = address_command)
```

Payload:

```text
while remaining > 15:
    send_write(mode = 3, phase = 3, payload = next 15 bytes)

if remaining == 1:
    send_write(mode = 1, phase = 1, payload = 1 byte)
else if remaining == 2:
    send_write(mode = 2, phase = 2, payload = 2 bytes)
else if remaining >= 3:
    send_write(mode = 3, phase = 3, payload = remaining bytes)
```

An invalid device index or zero length returns:

```text
0x80070057
```

The identified outer helper does not propagate errors from individual inner
writes and returns `0` after valid arguments. The hardware result is determined
by each NVMe command's result, not by this final HRESULT.

#### 6.4. AN1500 effect registers

Color:

```text
colour_register = u16(base_address + 0x0138)
colour_length = 3 * colour_count
indexed_write(colour_register, colour_buffer, colour_length)
```

Settings:

```text
register = 0xE060
payload = zero_buffer(16)
payload[0..4] = little_endian(effect_record.dword0)
payload[15] = 1
```

Settings are written when:

```text
previous_enable != 0 or new_enable != 0
```

Other registers:

| Operation | Register | Payload |
| --- | ---: | ---: |
| SaveSetting | `0xE0A0` | `0xCA` |
| LoadSetting | `0xE0A0` | `0xCE` |
| Auxiliary one-byte setter | `0xE0F2` | Caller byte |

`base_address` and the purpose of `0xE0F2` are unresolved.

#### 6.5. AN1500 information queries

Firmware:

```text
buffer[0..2] = [B5, 00]
send_write(mode = 0x00, phase = 0)

clear buffer
buffer[0] = 07
send_write(mode = 0x80, phase = 1)

send_read(mode = 0x86, phase = 3)
firmware_info = response_buffer[9..15]   // 6 bytes
```

RGB info:

```text
buffer[0..2] = [E4, 38]
send_write(mode = 0x00, phase = 0)

clear buffer
buffer[0] = 30
send_write(mode = 0x80, phase = 1)

result = []
repeat 8 times:
    send_read(mode = 0x86, phase = 3)
    append response_buffer[9..15]

require len(result) == 48
```

Watchdog:

```text
buffer[0..2] = [06, 06]
send_write(mode = 0x00, phase = 0)
send_read(mode = 0x81, phase = 1)
return response_buffer[8]
```

The semantics of the 48 RGB-info bytes and watchdog byte are unresolved.

### 7. WD P40

#### 7.1. Discovery

Controller lock:

```text
Global\WD_P40_Game_Drive
timeout = 3000 ms
```

Drive count:

```text
HKLM\SYSTEM\CurrentControlSet\Services\Disk\Enum
value = Count
fallback limit = 16
```

For each `\\.\PHYSICALDRIVE<n>`:

```text
DeviceIoControl(
    IOCTL_STORAGE_QUERY_PROPERTY = 0x2D1400,
    input = zero_buffer(12),
    input_length = 12,
    output_length = 512)
```

Vendor and product strings are concatenated. The first `17` wide characters
must match:

```text
WD P40 Game Drive
```

The register is then read:

```text
register = 0xF000
selector = 0
response length = 32
```

A candidate is accepted when:

```text
response[28] == 0x68 or response[29] == 0x02
```

#### 7.2. P40 SCSI pass-through

IOCTL:

```text
0x4D014
```

SCSI pass-through-compatible header:

| Offset | Size | Value |
| ---: | ---: | ---: |
| `0` | `2` | Structure length `56` |
| `2` | `1` | Returned SCSI status |
| `6` | `1` | CDB length `16` |
| `7` | `1` | Sense length `18` |
| `8` | `1` | Data direction |
| `12` | `4` | Transfer length |
| `16` | `4` | Timeout `7` seconds |
| `24` | `8` | Data-buffer pointer |
| `32` | `4` | Sense offset `60` |
| `36` | `16` | CDB |

Executor:

```text
input length = 56
output length = transfer_length + 78

success =
    DeviceIoControl succeeded
    and returned_scsi_status == 0

failure HRESULT = 0x80004005
```

On failure, the sense key, ASC, and ASCQ are retained.

Register write:

```text
CDB[0..5] = [F6, 41, 53, register_high, register_low]
CDB[5..12] = 00
CDB[12] = payload_length
CDB[13..16] = 00

direction = 0
transfer_length = payload_length
data = payload
```

Register read:

```text
CDB[0..5] = [F7, 41, 53, register_high, register_low]
CDB[5] = selector
CDB[6..13] = 00
CDB[13] = 0x80 if selector != 0 else 0x20
CDB[14..16] = 00

direction = 1
transfer_length = 128 if selector != 0 else 32

sleep 30 ms after IOCTL
```

#### 7.3. P40 effect normalization

Input entry:

```text
byte 0, byte 1, byte 2, unused
```

Wire color:

```text
wire[3*i + 0] = input[4*i + 0]
wire[3*i + 1] = input[4*i + 2]
wire[3*i + 2] = input[4*i + 1]
```

Effect:

```text
if selector == 0:
    colour_register = 0x8100
    settings[0] = 1
    settings[1] = 0
else:
    colour_register = 0x8160
    settings[0] = 0

    if selector == 0xFF:
        settings[1] = 5
    else if selector == 0xF0:
        settings[1] = 0
    else:
        settings[1] = low8(selector)
```

Additional settings:

```text
settings[2] =
    input2 if input2 in [0, 1, 2, 0xFE, 0xFF]
    else 0

settings[3] =
    input3 if input3 in [0, 1, 2]
    else 0
```

#### 7.4. P40 effect write

```text
function p40_set_effect(device, colors, settings):
    open_interface(device)

    error |= write_register(
        colour_register,
        normalized_color_bytes,
        3 * color_count)

    if previous_settings_byte0 == 0 or settings[0] == 0:
        error |= write_register(0x8020, settings[0..4], 4)
        error |= write_register(0x802F, [01], 1)

    if error == 0:
        previous_settings_byte0 = settings[0]

    close_interface(device)
    return error
```

The condition `previous == 0 OR new == 0` applies only to P40 and must not be
replaced with the MAXIO condition `previous != 0 OR new != 0`.

### 8. DeviceHalDetect and the ACPI Boundary

The following functions select a package/backend but are not a wire protocol:

```text
MbHalDetect
DramHalDetect
M.2 detection
RgbHeaderDetect
ArgbHeaderDetect
MatrixLEDDetect
```

`AcpiMbif` passes a COM/SAFEARRAY envelope. The caller payload and underlying
ACPI method are unresolved in the identified branch.

### 9. Complete Algorithm

```text
function discover_storage_rgb():
    enumerate physical NVMe/SCSI drives, USB interfaces and PnP identities

    for each candidate:
        select exactly one backend from identity and active read-only probe:
            Patriot Gen4
            Patriot Gen3
            ENE MAXIO/Inbox
            JMicron
            ASMedia
            Realtek
            D50
            AN1500
            P40

        run that backend's signature query
        retain transport path, device index, backend kind,
               register base fields and LED count
```

```text
function set_storage_effect(device, request):
    lock device/backend mutex
    normalize colors and settings using device.backend

    match device.backend:
        Patriot -> build Patriot effect packet
        ENE MAXIO -> write color register, 0x8020, 0x802F
        JMicron -> 8-byte padded I2C chunks
        D50 -> WinUSB 0x80 register writes
        AN1500 -> NVMe indexed writes
        P40 -> SCSI F6 register writes

    propagate the status available from the selected transport
    update cached previous effect only under that backend's confirmed rule
    release mutex
```

### 10. Unresolved Values

| Backend | Unresolved part |
| --- | --- |
| Patriot Gen3 | Lower-level `Command_5012`/receive framing |
| Patriot Gen4 bridge | SCSI bridge type `0/1` vendor commands |
| ENE MAXIO | Common numeric color-base register |
| MAXIO alternate library | Native firmware-download CDB |
| ASMedia | LED-control payload |
| Realtek | Lower-level SPTI CDB |
| JMicron | Semantics of register `0x80F1` |
| D50 | Interface class GUID and common base address |
| AN1500 | Common base address, `0xE0F2`, RGB-info/WDT semantics |
| P40 | UI names for normalized settings fields |
| AcpiMbif | ACPI method and payload |

---

## Module 17. Matrix, Slash, TUF, and Additional Lighting Controllers

### 1. Matrix/AniMe HID transport

The report ID and Feature report length come from the HID descriptor of the selected
Matrix collection.

```text
mutex = Global\AacNBHalMatrixMutex
mutex timeout = 3000 ms
write/read length = FeatureReportByteLength
padding = zero
post-write delay = 20 ms
```

```text
function matrix_set(logical_packet):
    require logical_packet[0] == descriptor report ID
    require len(logical_packet) <= FeatureReportByteLength

    lock Matrix mutex, timeout 3000 ms
    request = pad(logical_packet, FeatureReportByteLength)
    result = SetFeature(request)
    sleep(20 ms)
    unlock
    return result
```

```text
function matrix_query(logical_packet):
    lock Matrix mutex, timeout 3000 ms
    require SetFeature(pad(logical_packet, FeatureReportByteLength))
    sleep(20 ms)

    response = zero_buffer(FeatureReportByteLength)
    response[0] = report_id
    require GetFeature(response)
    unlock
    return response
```

There is no universal Matrix report ID `0x5D`.

### 2. Matrix settings

| Operation | Packet |
| --- | --- |
| Setting C3, state A | `[RID, C3, 01, 00]` |
| Setting C3, state B | `[RID, C3, 01, 80]` |
| EC anime on | `[RID, C4, 01, 00]` |
| EC anime off | `[RID, C4, 01, 80]` |
| Matrix mode | `[RID, C0, 04, mode, 00]` |
| GA401 LED | `[RID, BC, 00, 00, 00]` |

The following are confirmed in Matrix mode:

```text
0
3
```

The user-facing meaning of C3 and the complete C0 mode table are absent.

```text
function set_matrix_settings(c3_high_state, anime_enabled, mode):
    matrix_set([RID, C3, 01, 80 if c3_high_state else 00])
    matrix_set([RID, C4, 01, 00 if anime_enabled else 80])
    matrix_set([RID, C0, 04, mode, 00])
```

### 3. Matrix power/save mask

Write:

```text
packet = [RID, C5, mask]

mask bit 3 = start_state    == 2
mask bit 2 = shutdown_state == 2
mask bit 1 = sleep_state    == 2
mask bit 0 = save_state     == 2
```

```text
function encode_matrix_power(start, shutdown, sleep, save):
    mask = 0
    mask |= (start    == 2) << 3
    mask |= (shutdown == 2) << 2
    mask |= (sleep    == 2) << 1
    mask |= (save     == 2) << 0
    return mask
```

Read:

```text
response = matrix_query([RID, C6])
require len(response) >= 3
mask = response[2]
```

Decode each bit:

```text
bit set   -> Armoury state 2
bit clear -> Armoury state 1
```

### 4. Matrix rendered content

GA401 script content is passed through a service mediator and
`SetGA401LEDScript.xml`. Feature packets for raw frame chunks and finalization
behind this service boundary were not recovered. Commands C0/C3/C4/C5/C6/BC
do not replace frame upload.

### 5. Slash support

```text
response = matrix_query([RID, D1, 01, 00, 01])
require len(response) >= 6
supported = (response[5] & 0x01) != 0
```

The transport result and `supported` are returned separately.

Minimum Armoury firmware policy:

| Family | Minimum firmware |
| --- | ---: |
| `GA403` | `12` |
| `GU605` | `12` |
| `GA605` | `7` |

These limits come from software policy, not the `D1` response.

### 6. Slash command map

| Operation | Request | Completion/read field |
| --- | --- | --- |
| Mapping read | `[RID, D2, 02, 01, 08, event]` | `response[6] != 0` |
| Single assignment | `[RID, D3, 03, 01, 08] + caller data` | SetFeature only |
| Trigger | `[RID, D4, 00, 00, 01, event]` | SetFeature |
| Stop software mode | `[RID, D7, 00, 00, 01, AC]` | SetFeature |
| Power-saving write | `[RID, D5, 00, 00, 03, state, threshold]` | SetFeature |
| Master, selector `!= 0` | `[RID, D8, selector, 00, 01, state]` | SetFeature |
| Master, selector `0` | `[RID, D8, 00, 00, 02, A5, state]` | SetFeature |
| Effect table | `[RID, D2, 03, 00, 0C]` | `response[6]` is logged as success |
| Power-saving read | `[RID, D5, 00, 01, 03]` | `response[5..6]` |
| UUID/page query | `[RID, D2, 01, page, 40]` | `response[5] != 0` |

Bytes `AC` and `A5` in the table are hexadecimal bytes `0xAC` and `0xA5`.

### 7. Slash Boolean and Threshold Encoding

Power-saving and master state:

| Logical | Wire state |
| --- | ---: |
| `true` | `0x00` |
| `false` | `0x80` |

Threshold:

| Logical | Wire |
| ---: | ---: |
| `10` | `0x0A` |
| `20` | `0x14` |
| `30` | `0x1E` |
| `40` | `0x28` |
| `50` | `0x32` |
| `100` | `0xFF` |
| Invalid input | `0x14` |

```text
function encode_slash_threshold(value):
    return {
        10: 0x0A,
        20: 0x14,
        30: 0x1E,
        40: 0x28,
        50: 0x32,
        100: 0xFF
    }.get(value, 0x14)
```

Power-saving read:

```text
response = matrix_query([RID, D5, 00, 01, 03])
require len(response) >= 7

enabled = response[5] == 0
threshold = decode threshold table from response[6]
```

The switch read uses a D8 query with byte `3 = 1`:

```text
selector != 0 -> raw state = response[5]
selector == 0 -> raw state = response[6]

raw == 0 -> logical true
raw != 0 -> logical false
```

The complete D8 read request beyond changing byte `3` was not captured in the
identified branch.

### 8. Slash UUID/frame upload

Page/UUID query:

```text
[RID, D2, 01, page, 40]
```

Frame record:

```text
7 bytes
```

One report contains:

```text
8 records
```

```text
function upload_slash_records(page, records):
    require FeatureReportByteLength >= 63
    require len(records) > 0
    require every record length == 7

    frame_count = ceil(len(records) / 8)
    require frame_count <= 0xFF

    for frame_index in 0 .. frame_count - 1:
        report = zero_buffer(FeatureReportByteLength)
        report[0..6] = [
            RID,
            D3,
            01,
            page,
            40,
            frame_count
        ]
        report[6] = frame_index

        frame_records = records[8*frame_index .. 8*(frame_index+1)]
        copy each 7-byte record consecutively from report[7]

        if frame_index == frame_count - 1:
            report[4] = 7 * (len(records) % 8) + 8

        require SetFeature(report)
```

Final frame:

| `record_count % 8` | Byte `4` |
| ---: | ---: |
| `0` | `8` |
| `1` | `15` |
| `2` | `22` |
| `3` | `29` |
| `4` | `36` |
| `5` | `43` |
| `6` | `50` |
| `7` | `57` |

When the count is divisible by eight, byte `4` is `8`, not `0x40`.

The basic-effect and notification pools first read the D2 table response, then
reuse the entire response report, replace the command with D3/subcommand `4`,
and write the effect to byte `6` or `8`. The remaining bytes stay
response-derived. A standalone packet without a preceding D2 query was not
recovered.

### 9. TUF Aura WMI

The basic effect uses two-argument WMI:

| Branch | Device ID |
| --- | ---: |
| One-zone red | `0x0010005A` |
| RGB | `0x00100056` |

Mode mapping:

| Internal mode | Firmware mode |
| ---: | ---: |
| `2` | `10` |
| `3` | `2` |
| Other | Unchanged |

Arguments:

```text
cmd1 =
    (G << 24)
    | (R << 16)
    | (firmware_mode << 8)
    | low_argument

cmd2 = B
```

Speed is added only for firmware mode `1` or `2`:

| Internal speed | `cmd2` high byte |
| ---: | ---: |
| `1` | `0xF5` |
| `2` | `0xEB` |
| `3` | `0xE1` |

```text
cmd2 |= speed_code << 8
```

`low_argument` remains the raw low byte.

### 10. TUF General Settings and WDL

General settings:

```text
Device ID = 0x00100057
arg = (arg1 << 16) | (arg2 << 8) | 0xBD
```

WDL:

```text
raw = DSTS(0x0010005C)
present = (raw & 0x10000) != 0
current = raw & 0x01
```

TUF setters do not perform separate hardware readback.

### 11. Relationship to Other Aura Branches

Complete firmware-preset writers are described in Module 3:

| Branch | Protocol |
| --- | --- |
| Per-key custom | `B8/04` effect records, `B8/03` selectors, `B8/01` RGB, `B8/02` timing, optional `B8/05` LogoIndex |
| Desktop normal | `B3` zone `0`, then `B4`, `B5` |
| Desktop custom | Four `B3` packets, zones `1..4`, then `B4`, `B5` |
| GZ700 wireless | Report ID `0x5A`, SetFeature |
| GZ700 mainboard | Report ID `0x5E`, Output/Feature |
| Bump | Role-specific `B3`, then `B4`, `B5`; power packet `BD` |

Aura Creator software frames pass through LightingService/COM separately from
these firmware presets.

### 12. Complete Algorithm

```text
function discover_matrix_slash_tuf():
    for each ASUS HID collection:
        parse descriptor and exact Feature report lengths
        identify Matrix role from device routing data

        if Matrix role:
            use descriptor report ID
            query/read supported Matrix state

            slash = query [RID, D1, 01, 00, 01]
            if slash support bit is set:
                apply family firmware minimum
                expose only commands supported by valid query responses

    probe TUF WMI Device IDs independently
    expose one-zone/RGB/general/WDL controls per successful branch
```

```text
function set_matrix_power(state):
    mask = encode four state fields
    matrix_set([RID, C5, mask])

    response = matrix_query([RID, C6])
    require response[2] == mask
```

```text
function set_slash_power_saving(enabled, threshold):
    state = 00 if enabled else 80
    threshold_wire = encode_slash_threshold(threshold)

    matrix_set([RID, D5, 00, 00, 03, state, threshold_wire])
    current = matrix_query([RID, D5, 00, 01, 03])
    compare decoded current state
```

### 13. Unresolved Values

| Branch | Unresolved part |
| --- | --- |
| Matrix C3 | User-facing semantics of the two states |
| Matrix C0 | Complete mode table |
| GA401 rendered frames | Raw chunk/finalize protocol behind the service mediator |
| Slash D8 read | Complete query packet |
| Slash mapping/effect table | Complete response schema |
| Slash basic/notification | Standalone write without a response-derived template |
| Per-key `21×8` | Physical mapping of the grid to the keyboard layout |
| TUF `low_argument` | Semantics of the low byte |

---

## Module 18. Scenario Profiles, Events, and State Restoration

### 1. ApplyProfile flow

A scenario profile runs under a shared scenario lock.

Before `LoadProfile`, the following are constructed:

```text
isAutoApply = true
PROFILE_FILE_NAME
PROFILE_NAME_NEW
RootFolder
XmlFolder = UserProfile
```

Restore source:

```text
Config/OrignProfileSetting.xml
```

`LoadProfile` parses the profile and passes operations to the corresponding
plugins. There is no separate HID/WMI packet containing the entire profile.

### 2. Original-state snapshot

Before auto-apply, the following are saved:

```text
ESSStatus
TouchPadStatus
ROGKeyStatus
OverDriveStatus
WinKeyStatus
TouchScreenStatus
```

Backend for each field:

| Snapshot field | Backend |
| --- | --- |
| `ESSStatus` | ASUS WMI `0x00060091` |
| `TouchPadStatus` | HCONTROL and registry cache |
| `ROGKeyStatus` | HCONTROL/event branch |
| `OverDriveStatus` | Selected OD backend |
| `WinKeyStatus` | ASUS WMI `0x00130024` |
| `TouchScreenStatus` | ASUS WMI `0x00050036` |

The snapshot stores each logical state together with the backend through which it was read.

### 3. ATK event mask

| `ATKCommand` bit | State |
| ---: | --- |
| `0` | WinKey |
| `1` | ROGKey |
| `2` | ESS |
| `4` | TouchPad |
| `7` | OverDrive |
| `9` | TouchScreen |

```text
logical_state = ATKStatus == 1
```

An ATK event updates the cache and invokes the callback for the corresponding
state. It does not replace that state's read or write backend.

The system-function branch for volume/mute uses Windows CoreAudio. It contains
no ASUS firmware command.

### 4. XML routing

Confirmed sections:

```text
HARDWARE
THIRDPARTYAPP
SERVICE_APP
PERIPHERAL_DEVICE
LINKED_APP
```

| Section | Handler |
| --- | --- |
| `HARDWARE` | Hardware plugins/backends |
| `THIRDPARTYAPP` | Third-party application integration |
| `SERVICE_APP` | Service plugin |
| `PERIPHERAL_DEVICE` | Peripheral HAL/plugin |
| `LINKED_APP` | Linked-application routing |

ConfigXML, AEF, and service plugins receive their sections separately. The exact
cross-plugin order, continuation after a partial failure, and overall rollback
were not recovered in one centralized path.

### 5. State record

```text
ProfileState:
    control_id
    value
    source              // firmware, kernel, HID, OS policy, profile file
    backend_id
    physical_parent
    endpoint_role
    readback_available
    acknowledgement_available
    requires_reboot
    active
    pending
```

`pending` and `active` are separated for MUX, PCIe generation, and other
operations that take effect after reboot.

### 6. Apply/restore state machine

```text
function apply_profile(profile):
    operations = parse profile sections
    applied = []

    for operation in deterministic backend order:
        capability = resolve runtime capability(operation.control_id)
        require requested value is valid for capability

        original = read through operation.backend
        store original with backend and endpoint provenance

        result = apply one command
        if transport or command acknowledgement failed:
            restore(applied in reverse order)
            return failure

        if readback is available:
            current = read through the same backend
            if current != requested:
                restore(applied in reverse order)
                return failure

            verification = AppliedVerified
        else:
            verification = AppliedUnverified

        applied.push(operation, original, verification)

    return applied
```

```text
function restore(applied):
    results = []

    for entry in reverse(applied):
        result = apply entry.original through entry.original.backend

        if entry.original.readback_available:
            restored = read through the same backend
            result.verified = restored == entry.original.value
        else:
            result.verified = false

        results.push(result)

    return results
```

A command without acknowledgement/readback remains `AppliedUnverified`. Sending
it and sending the original value back are recorded separately from a
confirmed restoration.

### 7. Telemetry DSTS map

| Device ID | Presence rule | Parser |
| ---: | --- | --- |
| `0x00110013` | Caller does not require the presence bit | CPU fan RPM = `(raw & 0xFFFF) * 100` |
| `0x00110014` | Caller does not require the presence bit | GPU fan RPM = `(raw & 0xFFFF) * 100` |
| `0x00110031` | Requires `raw & 0x10000` | System fan RPM = low `u16 * 100` |
| `0x00120094` | Requires `raw & 0x10000` | CPU temperature = low signed `i16` |
| `0x00120079` | Requires `raw & 0x10000` | CPU voltage = low `u16`, unit unresolved |
| `0x00120093` | Requires `raw & 0x10000` | TGP = low `u16`, unit unresolved |

```text
function read_policy_telemetry(id):
    raw = DSTS(id)
    require raw != 0xFFFFFFFE

    if id in [0x00110031, 0x00120094, 0x00120079, 0x00120093]:
        require (raw & 0x10000) != 0

    match id:
        0x00110013, 0x00110014, 0x00110031:
            return (raw & 0xFFFF) * 100

        0x00120094:
            return sign_extend_i16(raw & 0xFFFF)

        0x00120079, 0x00120093:
            return raw & 0xFFFF
```

CPU temperature receives no additional scaling.

### 8. Verified Telemetry Fixture

| Device ID | Raw | Decoded |
| ---: | ---: | --- |
| `0x00110013` | `0x0001001A` | `2600 RPM` |
| `0x00110014` | `0x00010017` | `2300 RPM` |
| `0x00110031` | `0x0001001A` | `2600 RPM` |
| `0x00120094` | `0x0001002C` | `44 °C` |
| `0x00120079` | Unsupported | — |
| `0x00120093` | `0x00010032` | Raw `50` |

Telemetry units do not apply to same-named write controls without separate
setter contract.

### 9. Re-Probe After Events

```text
function handle_atk_event(command_mask, status):
    state = status == 1

    for each known ATK bit set in command_mask:
        invalidate the corresponding cached control
        publish event state

        if control has a hardware read backend:
            schedule command-specific readback
```

USB hotplug, resume, and firmware reset additionally invalidate endpoint
identity and runtime capability. Profile restoration uses the new probe result,
not the old handle.

### 10. Unresolved Values

| Branch | Unresolved part |
| --- | --- |
| Cross-plugin apply | Exact Armoury ordering |
| Partial failure | Whether each plugin continues after its own error |
| Aggregation | Common acknowledgement format between plugins |
| Rollback | Exact Armoury rollback order and retry policy |
| HCONTROL | Complete ROGKey/TouchPad event and setter packets |
| Firmware notifications | Complete code-to-capability invalidation table |

---

## Module 19. Common Capability Model and Implementation Boundaries

### 1. Runtime capability

```text
PhysicalDevice
    stable_parent_id
    vid
    pid
    serial?
    firmware_generation?
    platform_identity

Endpoint
    physical_parent
    path
    role
    backend
    usage_page?
    usage?
    report_id?
    input_length?
    output_length?
    feature_length?

Capability
    control_id
    endpoint_role
    backend
    device_id_or_report
    present
    readable
    writable
    raw_probe
    value_layout
    allowed_values[]
    unit?
    minimum?
    maximum?
    default?
    step?
    range_source?
    acknowledgement
    readback
    requires_reboot
    volatile
    resume_action
```

Sources:

| Source | Data |
| --- | --- |
| HID descriptor | Report IDs and exact length of each Input/Output/Feature report |
| Firmware status/capability response | Presence, generation, masks, ranges, and enums |
| Confirmed command contract | Layout, endianness, sentinels, write order, and validation |
| Vendor API | Range/default/current state only for that vendor backend |
| Platform policy | Verified bounds/default/step for the specific platform family |
| OS state | Active topology, power scheme, connector, and hotplug state |
| Saved settings | User-requested value with backend provenance |

Multiple endpoints under one USB parent belong to one `PhysicalDevice`.
A capability retains its endpoint role, so the same report ID on mainboard,
wireless, Matrix, and SmartWheel endpoints is not merged.

### 2. Capability resolution

```text
function resolve_capability(definition, platform):
    transport = open definition.backend
    if transport is unavailable:
        return UNSUPPORTED

    probe = definition.probe(transport)
    if probe is malformed or unsupported:
        return UNSUPPORTED

    capability.present = true
    capability.raw_probe = probe.raw

    if probe contains allowed values:
        capability.allowed_values =
            decode firmware values

    else if definition contains a confirmed enum:
        capability.allowed_values =
            definition.confirmed_allowed_values

    if value type is numeric and probe contains range/default/step:
        capability.range_source = FIRMWARE
        use decoded firmware range

    else if value type is numeric:
        policy = find verified platform policy

        if policy exists:
            capability.range_source = PLATFORM_POLICY
            use policy range/default/step

    capability.readable =
        definition has a confirmed current-state parser

    capability.writable =
        definition has a confirmed write layout
        and enum is complete for enum-valued controls
        and range/unit/sign are complete for bounded numeric controls
        and endpoint role is unambiguous

    return capability
```

For a raw diagnostic control, `present=true`, `writable=false` is valid.

### 3. Write result

```text
WriteResult
    transport_ok
    raw_response
    firmware_acknowledged?
    readback_supported
    readback_value?
    pending_reboot
    partial_operations[]
```

```text
function apply_value(capability, value):
    require capability.present
    require capability.writable
    validate value by unit/range/step/enum

    response = capability.write(value)
    require transport success

    acknowledgement =
        capability.parse_ack(response)

    if acknowledgement == REJECTED:
        return FirmwareRejected

    if capability.readback is confirmed:
        current = capability.read_current()
        require current == encoded/normalized value

    return structured WriteResult
```

`acknowledged = null` means the transport completed, but no
command-specific firmware acknowledgement was found.

### 4. Re-probe lifecycle

After resume, reboot, GPU hotplug, or a wireless transport change:

```text
close stale handles
enumerate physical endpoints again
merge endpoints into logical devices
reopen selected HID/WMI/vendor backends
repeat runtime capability probes
invalidate values whose backend disappeared
read confirmed current state
apply saved values only if they remain supported
leave reboot-pending settings separate from active state
```

The Aura AC/DC power mask is also reapplied when the
power source changes.

### 5. Contract Status

| Subsystem | Implementable part | Remaining boundary |
| --- | --- | --- |
| Device discovery | USB/HID topology, descriptor lengths, physical-parent merge, role-specific endpoints | Some Unify enums and ambiguous endpoint roles require hardware proof |
| Platform identity | DMI, ASUS Type 40 parser, product/profile keys | Most Type 40 `FEATURES` bits have no known consumer |
| ASUS WMI | Raw `ATKACPI`, scalar/indexed/block `DSTS/DEVS`, standard presence parser | Acknowledgement remains command-specific |
| Notebook Aura | `0x5D` handshake, `0x05`, `0x9E`, effect mask, `B3/B4/B5`, classic power | No protocol acknowledgement; extended AC/DC write not found |
| Per-key Aura | `B8/04`, `B8/03`, `B8/01`, `B8/02`, optional `B8/05`, finalize | No physical `21×8` key map or acknowledgement |
| Desktop/wireless/Bump Aura | Normal/custom builders, GZ700 RID routing, mainboard mirror, Bump sequence | No acknowledgement/readback; ambiguous endpoints require role proof |
| Performance/P-E cores | Recipe fields, WMI IDs, packed writes, constraints, and reboot lifecycle | No single confirmed cross-backend rollback order |
| Built-in fan control | Factory/lower-limit reads, 16-byte curves, Auto/range packing | No active user-curve readback; some units unresolved |
| Intel tuning | XTU control IDs and SDK lifecycle; PL1/PL2/VCore raw firmware paths | No Linux XTU backend; some firmware units/ranges unknown |
| AMD tuning | Ryzen SDK ABI/error mask; notebook WMI paths | No portable SDK backend; some WMI units/ranges unknown |
| GPU tuning | NVIDIA/AMD vendor branches and ASUS GPU WMI controls | Incomplete NVAPI/ADL ABI and some firmware units |
| GPU modes/eGPU | MUX/EDP WMI, Optimized inputs, eGPU selector, PCIe gen, dock HID/EGC/fans | Portable DDS/SAG/driver/BitLocker/display transition lifecycle |
| Display | WMI IDs/capability bits, display-profile buffer, G-Sync mapping, external OD boundary | OD hardware transport and AsusSplendid/LUT protocol |
| Custom hotkeys | Generation capability, layout, config, single/bulk writes, fixture | No write acknowledgement or semantic table for all function IDs |
| SmartWheel | HID role, events, modes, and writes | No write acknowledgement or mode `99` semantics |
| AIO | 65-byte `EC` transport, opcode map, fan/pump, sensors, LCD, and storage subsets | I829Ex/S452 lower command; some LCD/text/storage payloads |
| Motherboard | Intel/AMD SMBus, EC3572 indexed layer, master/children, ST9615 probe | Direct-host prepare/cleanup, AMD block stream, Aura36/Aura50 payloads |
| DRAM | CTI IOCTL ABI, SPD/topology scan, ASUS/ENE encoders, Micron subset | Complete Micron effect table and some scan/address semantics |
| M.2/external storage | Patriot, MAXIO, JMicron, D50, AN1500, and P40 transport/effect paths | Several vendor CDB/base addresses and ASMedia/Realtek payloads |
| Matrix/Slash/TUF | Matrix settings/power, Slash control/frame subset, TUF WMI encoder | Matrix content, Slash response-derived pools, TUF low argument |
| Scenario profiles | Apply/restore inputs, original-state fields, ATK map, telemetry | Exact cross-plugin order, aggregation, and Armoury rollback policy |

### 6. Lighting branches

| Branch | Confirmed write contract | Unresolved |
| --- | --- | --- |
| Notebook zone | Typed 16-byte `B3`, then `B4/B5` | Acknowledgement and commit-opcode semantics |
| Per-key | Four `B8` page types, effect records, selectors, optional LogoIndex, and finalize | Physical `21×8` key map, acknowledgement |
| Desktop | Normal zone `0`; custom zones `1..4`; `B4/B5` finalize | Ack/readback |
| GZ700 wireless | PID/RID route, descriptor-sized SetFeature, `B3/B8` builders | Ack/readback |
| GZ700 mainboard | Output/Feature route and mode conversion table | Acknowledgement/readback |
| Bump | Signature, role-specific `B3`, `B4/B5`, `BD` power | Ack/readback |
| Matrix | Descriptor RID, C0/C3/C4/C5/C6/BC | Rendered frame protocol |
| Slash | D1/D2/D3/D4/D5/D7/D8, UUID frames | Response-derived pool template and complete mapping schema |
| TUF | WMI `0x56/0x5A/0x57/0x5C` encoder | `low_argument` semantics and readback |

The endpoint role is selected before serialization. Notebook `0x5D/B3` is not
used as a fallback for Matrix, Slash, TUF, or an unknown USB interface.

### 7. Dock and eGPU Fans

Implementable flow:

```text
match dock HID VID/PID/usage and Feature report 0x5E
send ASUS Tech.Inc. handshake
read descriptor-sized D0/D1 responses with echo validation
parse fan telemetry at offsets 12..13 and 20..21
parse/write EGC configuration
write one of three 16-byte fan tables
disable custom fan through D1 selector
```

Fan curve and disable are SetFeature-only. Physical telemetry units and a
separate active-curve readback were not found.

Built-in fan IDs `0x00110024`, `0x00110025`, and `0x00110032` do not belong to
the dock transport.

### 8. GPU operating modes

Independent controls:

| Control | Backend |
| --- | --- |
| Hybrid/UMA state | WMI `0x00090020` |
| MUX | WMI `0x00090016` and DDS state |
| EDP | WMI `0x0009001B` |
| Dock presence/status | WMI `0x00090017/18` |
| eGPU selector | WMI `0x00090019` |
| Support bits | WMI `0x0009001C` |
| eGPU PCIe generation | WMI `0x0006005B` |
| Dock control/fans | HID Feature `0x5E` |

Optimized mode is computed from the power source, eGPU/dock state, and DDS/SAG
availability; there is no separate firmware enum for `Optimized`.

The portable sequence for DDS/SAG, display detach, BitLocker, driver/service
transition, rollback, and resume remains unresolved. ASUS GPU tuning IDs
`0x00120098/99/C0/C2` are not used as MUX commands.

### 9. Display controls

| Control | Implementable part |
| --- | --- |
| Display profile/refresh | 8-byte `DSTS(0x0005001C)` parser with offsets `0/4/6` |
| G-Sync/MUX support | Low-nibble mapping `0 -> 1`, `1 -> 0`, other -> `2` |
| Mini-LED/backlight/ABOT | WMI IDs, capability bits, and `DEVS == 1` callers |
| Panel Overdrive | `ODControlPath`, `IsInstalled/Get/Set`, read mapping |
| GameVisual | AsusSplendid request modes, EyeCare, and HDR calls |
| Brightness/refresh on Linux | Backlight and DRM backends |

The OD hardware transport resides inside the selected DLL. The AsusSplendid
pipe/protocol, LUT/ICC payload, and common resume order with MUX were not recovered.

### 10. Hotkeys and System Switches

Custom-hotkey implementation:

```text
status/generation capability
layout positions and horizontal/vertical validation
config readback by positional join
single write: key, function
bulk write: function, key
maximum 16 pairs per report
```

SmartWheel implementation:

```text
endpoint identity and support bit
F0/F1/F2/F3 input events
modes 0..6
mode, long-press acknowledgement and reset writes
```

Custom-hotkey and SmartWheel writes have no firmware acknowledgement.
The semantics of assignment function IDs `0x00..0x17` and SmartWheel mode `99`
are incomplete.

Touchpad, camera, and microphone remain HCONTROL/OS/registry branches without
a complete firmware contract. For an unknown notification `lParam`, volatile
states are invalidated and probed again.

### 11. Motherboard and Peripheral Detectors

| Family | Recovered lower level |
| --- | --- |
| AIO S750/S5F9/S7R7/S452Mx | 65-byte `EC` transport, status, retries, and family opcodes |
| Motherboard EC3572 | Intel/NCT and AMD SMBus host registers, indexed-register layer |
| ST9615 | 65-byte `EC B0` probe and strip mask |
| DRAM CTI | Packed 12-byte IOCTL ABI, SPD scan, and indexed writers |
| Patriot M.2 | Gen3/Gen4 discovery, NVMe envelopes, and effect packets |
| ENE MAXIO | Register writer and `0x4D008` envelope |
| JMicron | I²C-over-SCSI header and 8-byte chunking |
| WD D50 | WinUSB control transfers and register map |
| WD AN1500 | NVMe envelope, indexed chunks, and effect registers |
| WD P40 | SCSI F6/F7 register protocol and effect encoder |

`DeviceHalDetect` selects the corresponding HAL record; its dispatch name does
not replace the transport above.

`AcpiMbif` provides only the envelope:

```text
COM method iAcpiMbif
input  SAFEARRAY(VT_UI1)
output SAFEARRAY(VT_UI1)
```

The payload and underlying ACPI method were not recovered; this envelope is
not passed through `DSTS/DEVS`.

### 12. Scenario restore

| Event | Re-probe/apply |
| --- | --- |
| Aura HID reconnect/resume | Reopen endpoint, handshake, status, capability, supported saved effect, power mask |
| Matrix/Slash reconnect | Reopen descriptor role, query support/state, restore only supported controls |
| AC/DC change | Select AC/DC recipe, Aura power mask, fan/Whisper values |
| Firmware notification | Invalidate affected state; unknown code invalidates all volatile WMI controls |
| Dynamic core write | Keep requested state pending until reboot; active topology comes from OS |
| Dynamic Whisper shutdown | `DEVS(0x00090022, 0)` |
| Non-manual fan recipe | Return thermal policy to firmware-controlled branch |
| Dock/eGPU hotplug | Re-probe WMI status, HID role, EGC config and fan capabilities |
| Storage/DRAM USB hotplug | Drop old path/instance, repeat vendor identity and register probe |

Cross-plugin order for MUX, display, services, and profile rollback remains
unresolved. Operations with `requires_reboot` are not marked active until
the subsequent probe.