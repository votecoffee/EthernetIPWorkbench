# EthernetIPWorkbench _(assembly-scanner)_

<img src="docs/media/logo.png" alt="EthernetIPWorkbench logo" width="72" align="right">

Windows EtherNet/IP Class 1 scanner and CSV assembly logger.

**[Download Windows x64](https://github.com/votecoffee/EthernetIPWorkbench/releases/download/v0.1.2/EthernetIPWorkbench-win-x64.zip)** · [Watch the loopback demo](#loopback-demo)

![Assembly Scanner showing a live Class 1 loopback connection and decoded assembly inputs](docs/media/workbench.png)

EthernetIPWorkbench is the source repository for the Assembly Scanner desktop application. It opens cyclic IPv4 connections, displays device identity and live assembly data, stages typed output values, and records selected inputs to CSV. The GUI can run separate sessions for multiple adapters in one window. Each device session owns its TCP and UDP sockets, producer, receiver, output buffer and counters. The CSV writer runs independently.

## Table of Contents

- [Install](#install)
- [Usage](#usage)
- [Documentation and Codex skill](#documentation-and-codex-skill)
- [Verification](#verification)
- [Roadmap](#roadmap)
- [Maintainers](#maintainers)
- [Contributing](#contributing)
- [License](#license)

## Install

### Portable Windows x64 preview

- [Portable ZIP](https://github.com/votecoffee/EthernetIPWorkbench/releases/download/v0.1.2/EthernetIPWorkbench-win-x64.zip) with the GUI, CLI, sample profiles, and license notices. Extract it and follow the bundled [quick start](QUICKSTART.md).
- [Standalone GUI executable](https://github.com/votecoffee/EthernetIPWorkbench/releases/download/v0.1.2/assembly-scanner.exe) for Windows x64.
- [SHA-256 checksums](https://github.com/votecoffee/EthernetIPWorkbench/releases/download/v0.1.2/SHA256SUMS.txt) for both downloads.

To build the same package from a clean checkout matching `origin/main`, use Python 3.11 or newer and the toolchain below.

```powershell
git fetch origin
python tools/package_windows.py .local/dist
```

The packager builds with locked dependencies and includes the commit, toolchain and file hashes. Use `--offline` with a populated Cargo cache. Use `--toolchain` to select the recorded Rust toolchain when repeating an older build.

### Dependencies

Run the Windows x64 build on Windows with an OpenGL-capable graphics driver. Building from source requires the x64 MSVC Rust toolchain and Visual Studio C++ Build Tools. The loopback and CSV join tools use Python 3.11 or newer.

```powershell
rustup toolchain install stable-x86_64-pc-windows-msvc
$env:RUSTFLAGS = '-C target-feature=+crt-static'
cargo +stable-x86_64-pc-windows-msvc build --locked --release
```

## Usage

Launch the executable from the repository root so the sample paths resolve. For a standalone bundle, launch the executable beside its samples folder.

```powershell
.\target\release\assembly-scanner.exe
```

### Loopback demo

![Loopback adapter feeding live Class 1 input into Assembly Scanner, followed by the CSV capture](docs/media/loopback-demo.gif)

The demo uses the project's loopback adapter. It shows live decoded values, negotiated intervals, and the CSV rows produced by the Windows application.

### Navigate the workbench

Each device has its own tabbed workspace. Connection state, Connect/Disconnect, Profiles and capture-stop controls are above the tabs. Switching devices restores that device's current tab.

| Tab | Workflow |
|---|---|
| Device | Import an EDS, review network/assembly settings and read identity |
| Explore | Discover adapters, browse common CIP attributes and manage saved reads |
| Inputs | Primary value, named live readbacks and optional raw bytes |
| Outputs | Stage typed or raw output values, authorize and apply the buffer |
| Logging | Capture directory, duration, selected-column summary and CSV controls |
| Mappings | Define input/output types, endian/swap settings and CSV selection |
| Integration | Configure HTTP, MQTT and shared memory |
| Diagnostics | Actual intervals, socket timing, packet/loss counters and errors |

**Connect…** opens a review window with the selected identity, staged output/configuration bytes and required authorizations. A successful connection selects Inputs. **Record CSV…** opens Logging, where capture can be armed before connecting. **Stop capture and flush** is also available above every tab.

For a simplified station display with optional rolling average and peak-to-peak readouts and a live-adjustable time window, load a TOML with an [operator panel](docs/OPERATIONS.md#operator-panels-and-startup-profiles). Put the profile next to the executable as `assembly-scanner.toml` to open it at startup, or pass `--profile` with its path.

Use **Profiles…** to load/save a named TOML setup. Use **Manage devices…** to rename or remove a setup. Configuration and advanced timing, raw input bytes, and buffer/file rotation expand only when needed.

### Discover adapters and read CIP objects

Set the local NIC IPv4 address in **Device**, then open **Explore**. **Discover** sends one ListIdentity request. Use the default UDP broadcast, enter a known adapter address for UDP unicast, or choose **Discovery TCP** for a known endpoint. Select **Use adapter** to copy the responder's address into the current setup. Verify it with **Read identity** before opening cyclic I/O.

Select **List services** in Explore or run `list-services <adapter-or-bridge-ipv4> <local-ipv4>` to see the endpoint's advertised encapsulation version, CIP over TCP, and cyclic I/O over UDP. UDP is the default transport. Choose **TCP** beside the button or append `--tcp` to query over TCP. [ListServices inspection](docs/OPERATIONS.md#inspect-advertised-ethernetip-services)

For an explicit read, choose a common attribute or enter a class, instance and attribute as decimal or `0x` hex. Use instance zero for class attributes and enter `all` for Get_Attributes_All where the adapter implements it. For a routed read, set the first bridge's IP in **Device** and enter the port/link pairs in **Explore**, such as `1/3` for backplane slot 3. Enter extended port IDs in decimal. Use a link such as `hex:0080FE` for exact bytes specified by the device vendor. The result shows raw bytes and decodes supported standard attributes. Saved reads travel with the device's autosaved settings and exported TOML. Loading one fills the request form, including its route.

For a documented field within a reply, enable **Decode reply field** and enter its offset, type, and byte order. Save the request to reuse that selection in Explore or with `read-saved`. The result retains the complete raw reply.

Select **Read class info** beside the class field to inspect its revision, instance limits, and optional attributes and services advertised by the device. Expand a result for raw bytes or CIP status. The CLI `class-info` command provides the same inspection as JSON. [Class inspection](docs/OPERATIONS.md#inspect-a-cip-class)

Open **Attribute list read** to request several documented fixed-width attributes from the selected CIP instance in one exchange. Enter each attribute ID with its reply length in bytes. The GUI and `read-attribute-list` CLI report each returned value or rejection. [Attribute list reads](docs/OPERATIONS.md#read-a-cip-attribute-list)

Choose **Browse attributes** to fill the attribute field from common choices or optional instance attributes advertised by the target. Then choose **Read** or save the address as a request. [Attribute browsing](docs/OPERATIONS.md#browse-cip-attributes)

Select **List objects** to browse the classes advertised by a device's optional Message Router Object List. Selecting a class fills the read form for class inspection. The CLI `list-objects` command returns the same class IDs and raw reply. [Object List inspection](docs/OPERATIONS.md#browse-the-cip-object-list)

Select **Find instances** to browse instance IDs for the selected class when the target supports Find_Next_Object_Instance. Select a returned instance to fill the read form, or use **Next instances** to advance the cursor. The CLI `list-instances` command reads one page. [CIP instance browsing](docs/OPERATIONS.md#browse-cip-instances)

Choose a **Port Object** preset in Explore, then select **Read port info**. Instance 0 shows the port directory. A specific instance shows the reported port number, node address, and routing capabilities. The CLI `port-info` command exports the same fields. [Port Object inspection](docs/OPERATIONS.md#inspect-a-cip-port)

Choose **Network objects → TCP/IP Interface · Status**, then select **Read interface info** to see the reported IP address, mask, gateway, DNS servers, startup method, hostname, and Physical Link Object path. The CLI `tcpip-info` command exports these fields and their raw replies. [TCP/IP Interface inspection](docs/OPERATIONS.md#inspect-a-tcpip-interface)

Enable **Include multicast and session settings**, or pass `tcpip-info --diagnostics`, for the reported multicast TTL, address allocation, pending flag, and TCP encapsulation inactivity timeout. [Multicast and session settings](docs/OPERATIONS.md#inspect-multicast-and-session-settings)

Select **Read address conflicts** or run `acd-info` to check IPv4 address conflict detection and inspect the adapter's last recorded conflict, including the remote MAC and saved ARP data where available. [IPv4 address conflicts](docs/OPERATIONS.md#inspect-ipv4-address-conflicts)

Choose **Network objects → Ethernet Link · Speed**, then select **Read link info** for the selected port's reported speed, link state, duplex, MAC address, and available counters. The CLI `link-info` command exports the same results. [Ethernet Link diagnostics](docs/OPERATIONS.md#inspect-ethernet-link-diagnostics)

Enable **Include port settings and capabilities**, or pass `link-info --port-details`, for the port label, operating and administrative state, speed and duplex settings, and supported modes. [Ethernet port details](docs/OPERATIONS.md#inspect-ethernet-port-settings)

Choose **Network objects → LLDP neighbors** to look up the local port, MAC address, label, and management addresses recorded by a supporting target. Use `lldp-neighbor` for the same report from the CLI. [LLDP neighbor inspection](docs/OPERATIONS.md#inspect-lldp-neighbors)

Choose **Network objects → LLDP settings** or run `lldp-info` to check the device's global enable, configured transmit ports, timing, and advertised methods for reading the neighbor database. [LLDP settings](docs/OPERATIONS.md#inspect-lldp-settings)

Choose **Network objects → Device Level Ring · Status** to read the target's ring topology, network status, and active supervisor. Enable **Include supervisor details** to read fault counters and the last active nodes on supporting targets. The CLI offers the same inspection through `dlr-info`. [Device Level Ring diagnostics](docs/OPERATIONS.md#inspect-device-level-ring-status)

Select **Read ring participants**, or run `dlr-participants`, to see the active supervisor's recorded IPv4 and MAC addresses and compare the number of returned entries with its reported counts. For supervisors with a small reply limit, enable **Read participants in pages** or use `--paged`. [Ring participant list](docs/OPERATIONS.md#read-the-device-level-ring-participant-list)

Choose **Network objects → CIP Sync · Clock status** to read the device's PTP state, grandmaster identity, and reported clock offsets. Use `time-sync-info` for the same report from the CLI. [CIP Sync diagnostics](docs/OPERATIONS.md#inspect-cip-sync-clock-status)

Use **Explore → Common attributes → Parameter group** to browse a group's reported members. Select a row to fill the parameter read form. The `parameter-group` CLI command exports the same pages. Choose **Read all in one request** or `--all` when the adapter supports Get_Attributes_All. [Parameter group browsing](docs/OPERATIONS.md#browse-a-parameter-group)

Use **Explore → Common attributes → Parameter · Value**, then **Read parameter info**, to inspect a documented parameter instance's current value and metadata. Enable **Include scaling metadata** to inspect reported coefficients and links. The CLI `parameter-info --scaling` option provides the same metadata. [Parameter inspection](docs/OPERATIONS.md#inspect-a-device-parameter)

Choose **Network objects → Quality of Service · Explicit DSCP**, then select **Read QoS settings** for the selected target's configured DSCP values and 802.1Q tag setting where supported. The CLI `qos-info` command exports the same results. [QoS inspection](docs/OPERATIONS.md#inspect-quality-of-service-settings)

Choose **Connection Manager** in Explore, then select **Read connection counters** to inspect the target's cumulative open, close, rejection, and timeout totals. The CLI `manager-info` command exports the same results. [Connection Manager counters](docs/OPERATIONS.md#inspect-connection-manager-counters)

For a Forward_Open size rejection, **Diagnostics** shows the affected direction when the peer identifies it, the requested wire size, and any reported maximum. Explore and the CLI also interpret these rejections for Class 3 connections. [Forward_Open size diagnostics](docs/OPERATIONS.md#diagnose-a-forward_open-size-rejection)

For an RPI rejection, **Diagnostics** and the CLI show the requested intervals and any timing advice the peer supplied. Class 3 setup errors in Explore and the CLI use the same decoder. [Forward_Open timing diagnostics](docs/OPERATIONS.md#diagnose-a-forward_open-rpi-rejection)

Open **Connection data** under the same preset to inspect one active connection on a supporting target. Enter its connection number or the three identifiers from Forward_Open. The CLI `connection-data` command returns the same record as JSON. [Connection data](docs/OPERATIONS.md#inspect-one-active-connection)

For a running Workbench connection, **Diagnostics → Adapter connection record → Read active connection record** uses that scan's identifiers automatically. **Copy lookup selector** prepares the selector for the CLI.

Choose **Common attributes → Assembly · Data**, then select **Read assembly info** to inspect the selected instance's declared size and the actual explicit data bytes. The CLI `assembly-info` command reports both lengths and any difference. [Assembly inspection](docs/OPERATIONS.md#inspect-an-assembly)

Select **Check profile assembly sizes** in Explore, or run `check-assemblies <settings.toml>`, to compare the adapter's reported sizes with the profile's application payload lengths before connecting. [Profile assembly size check](docs/OPERATIONS.md#check-profile-assembly-sizes)

Choose **Common attributes → Device file directory** to find files advertised by a supporting device, including its embedded EDS. Select an entry and read its reported size, revision, checksum word, and encoding. Use `file-info` to export the directory or metadata. [Device file inspection](docs/OPERATIONS.md#inspect-device-hosted-files)

Use **Retrieve device file** and **Save verified file**, or the `fetch-file` CLI command, to save a byte-for-byte copy after the upload passes length and checksum checks. Open the saved plain EDS or gzip-compressed EDS bundle through the same import in **Device** or the `eds` CLI command. [Device file retrieval](docs/OPERATIONS.md#retrieve-a-device-file)

Use **Stage attribute write** in Explore to review and send a documented Set_Attribute_Single request. Enter hex or select **Enter typed value** to preview the encoded bytes. The CLI `write-attribute` previews the address, route and bytes offline and accepts typed entry with `--type`. Sending requires the reviewed device identity, including its serial number. For a readable attribute, **Require current value** or `--expect-current` checks the bytes before sending. **Read back after write** or `--readback` checks the returned bytes after acknowledgment. [Review and send an attribute write](docs/OPERATIONS.md#review-and-send-an-attribute-write)

Choose **Use Class 3** in the write review or pass `write-attribute --connected` for a device that requires connected explicit messaging. Identity verification, the write, and any value checks share the direct or routed Class 3 connection. The result reports Forward_Close separately. [Class 3 attribute writes](docs/OPERATIONS.md#send-a-class-3-attribute-write)

Save a write review as a reusable TOML draft. Reopen it in Explore or preview it with `write-draft <draft.toml>`. The draft preserves the exact bytes and connection options. Each send requires a reviewed target identity. [Save and reopen a write draft](docs/OPERATIONS.md#save-and-reopen-a-write-draft)

Read the current attribute from the write review or with `write-draft <draft.toml> --inspect`. In Explore, you can copy the returned bytes into the expected-value check. [Read the current value before review](docs/OPERATIONS.md#read-the-current-value-before-review)

Save the latest write result as JSON from Explore to keep the reviewed identity, staged bytes and device replies together. [Save an attribute write receipt](docs/OPERATIONS.md#save-an-attribute-write-receipt)

Recheck the current attribute from an Explore write result or a saved receipt. Workbench verifies the recorded device identity before comparing its current bytes with the staged bytes. [Check the current value from a receipt](docs/OPERATIONS.md#check-the-current-value-from-a-receipt)

Open a saved GUI or CLI receipt in **Explore → Saved write receipts** to review the recorded outcome, address, identity and staged bytes offline. [Reopen a write receipt](docs/OPERATIONS.md#reopen-a-write-receipt)

Save a completed follow-up as timestamped JSON from either write result view. The export includes the historical write outcome and the later comparison. [Save a current-value check](docs/OPERATIONS.md#save-a-current-value-check)

Reopen a saved current-value check in Explore or with `write-receipt <file.json>` to review the recorded comparison offline. [Review a saved check](docs/OPERATIONS.md#review-a-saved-current-value-check)

~~~powershell
.\target\release\eipmaster-cli.exe discover 127.0.0.1 127.0.0.1
.\target\release\eipmaster-cli.exe read 127.0.0.1 127.0.0.1 0x01 1 6
.\target\release\eipmaster-cli.exe class-info 127.0.0.1 127.0.0.1 0x01
.\target\release\eipmaster-cli.exe read-attribute-list 127.0.0.1 127.0.0.1 1 1 1:2 4:2 6:4
.\target\release\eipmaster-cli.exe read 192.0.2.10 192.0.2.11 0x01 1 6 --route 1/3
.\target\release\eipmaster-cli.exe read-saved .local\device.toml "Serial number"
.\target\release\eipmaster-cli.exe read-saved-all .local\device.toml
~~~

The commands return JSON. A CIP rejection returns its general and extended status words and a nonzero exit code. Routed reports identify whether the reply came from the router or the target. [Saved request format](docs/OPERATIONS.md#discover-and-read).

Use **Explore → Saved reads → Read all saved** or CLI `read-saved-all` to run the requests in profile order on one registered session. The GUI's **Read mode** picker offers the same sequential, grouped and Class 3 modes as the CLI. Choose **Unconnected sequential** for a list with different routes or a mix of direct and routed requests. Expand **Saved read results** to inspect each reply or error. [Batch results](docs/OPERATIONS.md#run-all-saved-reads)

In either Multiple Service Packet mode, expand **Packet plan** to review the packet layout before connecting. Add `--plan` to the CLI packet command for the same offline preview as JSON. [Preview packet sizes](docs/OPERATIONS.md#preview-packet-sizes)

After a packet read, open **Saved read results → Packet sizes** to compare estimated reply lengths with the observed CIP sizes. Choose **Save JSON** to keep the batch in the output directory configured in Logging. [Packet measurements](docs/OPERATIONS.md#compare-estimated-and-observed-packet-sizes)

For targets that support unconnected Multiple Service Packet, add `--multiple-service-packet` to CLI `read-saved-all` to group reads into CIP requests sized for direct or shared-route batches. The JSON retains each decoded reply and CIP error. [Packet mode](docs/OPERATIONS.md#combine-reads-in-unconnected-packets)

Set **Unconnected CIP packet limit** in Explore or `[app].cip_unconnected_packet_limit` in a saved profile when an adapter or bridge requires a different planning budget. The default is 504 bytes. [Unconnected packet limit](docs/OPERATIONS.md#choose-an-unconnected-packet-limit)

Add `--connected` to run saved reads on one Class 3 connection and report its Forward_Close outcome. Leave all routes unset for a direct connection, or set the same route on every saved read and enter the first bridge's IP in **Device**. [Connected read mode](docs/OPERATIONS.md#run-class-3-connected-reads)

Class 3 saved reads default to 504 bytes per direction. In Explore, set **Class 3 request size** and optionally enable **Use separate Class 3 reply size**. The CLI uses the same profile settings. Either direction above 511 bytes selects Large Forward_Open. [Class 3 connection sizing](docs/OPERATIONS.md#choose-a-class-3-connection-size)

Enable **Split on CIP packet size rejection** in either packet mode, or pass `--split-on-size-rejection` with `--multiple-service-packet`, to retry explicitly size-rejected groups in smaller packets. [Size-rejection recovery](docs/OPERATIONS.md#split-a-packet-after-a-cip-size-rejection)

Combine `--connected --multiple-service-packet` to group the saved reads on that Class 3 connection. Set **Expected reply size for batching** on a saved read, or enter `reply_bytes` in its TOML entry, to account for the full reply payload. A failed packet keeps earlier read results and the separate close outcome. [Connected packet mode](docs/OPERATIONS.md#combine-reads-on-a-class-3-connection)

### Save and restore settings

The Windows GUI automatically remembers the device list and selected device in `%LOCALAPPDATA%\EIPMaster\last-session.toml`. It saves edited settings while the window is open and on a normal close. Each setup includes device and NIC settings, imported EDS profiles and overrides, assembly mappings, staged bytes, and CSV and scheduler preferences. An older single-device session opens as **Device 1**. The app starts offline. Confirm the bench and any output or configuration writes again for each device before connecting.

To open a saved setup on Windows, go to **Profiles… → Browse…**, choose the TOML file, and select **Load**. Use **Save as…** to choose a new destination. You can also enter a path in **Settings TOML** and select **Save**. Select **Replace profile** when prompted to update an existing file. Stop capture and disconnect before loading or saving a profile. Older profiles still load. The optional `[app]` table stores the capture directory, buffer capacity, rotation limits, scheduler, and automatic reconnect preference.

Saving with an EDS connection selected includes that profile’s imported values, identity, RPI limits, and mapping suggestions. The TOML reopens with your effective settings and works by itself. The CLI `validate` command uses the saved EDS metadata automatically. [Named profile format](docs/OPERATIONS.md#start-offline)

To update that metadata, enter the revised EDS path in **Device** and choose **Refresh EDS metadata**. Review the comparison in **Offline profile check** and save the TOML again. Your effective settings, mappings, and staged bytes carry through the refresh.

Use CLI `compare-eds` before refreshing to review changes to identity, RPI limits, declared values, and typed assembly fields. It also reports whether the revised connection passes the GUI’s refresh checks. [Compare EDS revisions](docs/OPERATIONS.md#compare-eds-revisions)

### Work with multiple adapters

Choose **Add device**, give the setup a name, then enter its settings or load a named TOML profile. Use the **Devices** list to switch between setups while other connections and captures keep running. Each setup has its own identity, connection state, counters, staged bytes, write confirmation, and capture controls. Stop capture and disconnect the selected device before removing its setup.

Use local UDP port 0 when the adapter supports an automatically assigned port. Two simultaneous connections cannot reserve the same fixed local IPv4 address and UDP port. If both adapters require the same fixed port, assign each connection a distinct supported local IPv4 bind address. A fixed port already in use outside Assembly Scanner can also cause a bind error.

### Select the cyclic producer scheduler

**Deadline** is the default. On Windows, **Deadline (above normal)** uses the same schedule and requests above-normal priority for that connection's cyclic producer thread. Select it in the device setup or use `schedule = "deadline_above_normal"` in the profile's `[app]` table. The app reports whether the request applied. **Tokio baseline** uses Tokio's skipped-tick scheduler.

The dashboard and CLI `send_timing` table separate the worst dispatch lateness from the longest wall-clock UDP send call. They also count send calls lasting at least the negotiated O→T interval. Dispatch lateness is available for deadline schedules. Missed send slots and packet sequence gaps are counted separately. [Headless priority comparison](VERIFICATION.md#producer-timing-and-thread-priority)

### Recover an input-only session

Select **Read identity**, verify the adapter, then enable **Reconnect automatically** and connect. The scanner checks the verified vendor, device type, product code, and serial number before each Forward_Open. Automatic reconnect is off by default and applies only to input-only heartbeat profiles with zero output and configuration bytes and O→T Run/Idle disabled. After a receive watchdog timeout or transport I/O error, the scanner waits 1, 2, then 4 seconds for up to three retries per manual connection. An identity mismatch or CIP rejection ends the retry sequence. **Disconnect** or **Cancel reconnect** stops retries for that device.

Keep capture armed to keep the original capture start and sample indexes across a reconnect. The next successful connection uses a new CSV generation. Live packet and spacing counters describe the current connection. A disk error disarms only the failed GUI capture and shows its unconfirmed row count. The scanner can still show live inputs, and other devices continue independently.

### Connect to a bench adapter

1. Enter the adapter IPv4 address and the local IPv4 address assigned to the scanner NIC.
2. For EDS setup, use **Browse…** next to **EDS source** or enter the vendor EDS path. Choose **Import** and select a connection profile. The importer prefers an available input-only profile. Expand **EDS source values and fields to review** for the imported values and fields needing input. The editable settings below override the imported values. The importer supports literal assembly paths and single-byte bracketed `ParamN` substitutions with declared defaults. It flags incompatible connection masks and unresolved paths.
3. For manual setup, choose **Manual settings** or load a TOML profile. Set the T→O input and O→T output or heartbeat connection points. Use payload sizes excluding transport headers, and confirm the sizes against the adapter. Enter each RPI in microseconds. Port zero requests an ephemeral local UDP port. Enter the selected NIC's fixed UDP port if the adapter requires it.
4. Set the Run/Idle option for each direction. Standard Forward_Open allows up to 509 bytes of assembly payload and optional Run/Idle header per direction after the two-byte Class 1 sequence. Enter the optional configuration instance and its hex bytes when required. If the EDS declares a supported target configuration layout, use **Stage typed configuration values** to edit named fields in that buffer. A configuration payload is applied in Forward_Open. Review the exact bytes before connecting.
5. After setting up the profile, choose **Read identity** while disconnected and verify the returned device. The **Device identity** panel compares the returned vendor ID, device type, product code, and revision with the fields declared by the selected EDS.
6. Prefer a supported **Input-only heartbeat profile** for logging. An exclusive-owner connection can take control immediately and sends the staged bytes. An O→T Run/Idle header asserts Run from the first frame. Confirm ownership and the specific output or configuration bytes before checking the authorization box. On an authorized output connection, **Apply staged outputs** swaps the cyclic buffer.
7. Open **Mappings** to define named inputs and outputs. The **Inputs** tab shows live named values and an expandable raw-byte view. Save the mapping and connection settings in a named TOML profile.

A successful identity read pins the vendor, device type, product code, and serial number for the next manual connection. **Connect** checks the pin in the TCP session that will carry Forward_Open and stops before opening I/O if the identity differs. A fresh successful read updates the pin. A failed refresh retains the prior pin. Editing the adapter or NIC address or the cyclic route, or loading a profile, clears it.

Open **Offline profile check** to review the effective assemblies, requested intervals, validation errors, and whether connecting would request output ownership, assert Run, or send configuration bytes. For a selected EDS profile, the check labels imported values, overrides, and manual entries. When the cyclic connection and its assembly omit a size, the importer can calculate it from a complete member list. The check identifies that value as an assembly definition width. Verify the actual payload configured on the device before connecting.

When the EDS declares numeric RPI bounds, **Offline profile check** shows them separately for scanner-to-adapter (O→T) and adapter-to-scanner (T→O). **Connect…** also flags requests outside those bounds. The app preserves your override and reports the actual Forward_Open intervals after the adapter accepts a connection.

For adapters requiring the large request format, enable **Use Large Forward_Open** under **Configuration and advanced timing**. It allows up to 1,400 assembly plus Run/Idle bytes per direction. Standard Forward_Open remains the default for saved profiles that omit this setting. The same section supports format 4 electronic keys in exact and compatible modes. The adapter applies its key matching rules. The application identity pin additionally checks the unit serial number. [Electronic key setup](docs/OPERATIONS.md#configure-an-electronic-key)

For adapters that produce variable-size T→O data, enable **Variable-size input (T->O)** in **Device** and enter the documented minimum and maximum payload lengths. All input mappings must fit in the minimum. The input view and software feeds show the bytes actually received. Fixed-size input remains the default. [Variable input settings](docs/OPERATIONS.md#configure-variable-size-input)

For an exclusive-owner profile that accepts variable O→T data, enable **Variable-size output (O->T)** under **Configuration and advanced timing**. Stage and authorize the exact bytes and payload length in **Outputs**. The scanner can change the payload length within the configured range while the connection runs. [Variable output settings](docs/OPERATIONS.md#configure-variable-size-output)

For a multicast producer, enable **Multicast input (T->O)** in **Device**. The scanner joins the group returned by the adapter on the selected NIC. O→T output or heartbeat stays unicast. [Multicast settings](docs/OPERATIONS.md#configure-multicast-input)

Choose **Listen-only** as the connection role to record an existing controlling connection's multicast input. Use the adapter's documented listen-only heartbeat assembly, or import the matching EDS profile. The listener sends an empty unicast heartbeat and takes no output ownership. Use a direct connection or the documented CIP route to the producer. [Listen-only settings](docs/OPERATIONS.md#configure-a-listen-only-connection)

For routed Class 1, enter the first bridge's IPv4 address and set the port/link path under **Device → CIP routing**. Controlling input-only and Exclusive Owner profiles can use unicast or multicast inputs. The first bridge sources the inputs on the scanner's Ethernet segment. Routed Exclusive Owner requires target identity verification and authorization of the staged output and configuration bytes. [Routed Class 1 setup](docs/OPERATIONS.md#configure-routed-class-1)

Select **Use default unicast UDP 2222** for profiles that expect that port with no T→O socket-address item in Forward_Open. [Default port settings](docs/OPERATIONS.md#use-default-unicast-udp-2222)

Keep device-specific presets, vendor files and raw captures in the Git-ignored `.local/` folder. The tracked [sample EDS](samples/loopback.eds) and [sample TOML](samples/loopback.toml) target the localhost fixture.

Set **CIP timeout code** in the GUI or `timeout_multiplier_code` in the TOML profile. Codes 0 through 7 represent factors of 4 through 512 in powers of two. Profiles that omit the setting use code 3 (32 times the interval). The app sends the code in Forward_Open and uses the returned input interval times that factor for its local receive watchdog. Before the first valid input, the scanner waits for the larger of two seconds and two returned input intervals. Preflight shows the watchdog calculated from the requested interval. Capture reports also show the local watchdog calculated from the interval the adapter returned.

### Map assembly values

Each field uses a zero-based byte offset and a type. Use offset 6 for the fourth 16-bit word. A single-bit field uses an LSB-first index from 0 to 7 within its byte. **Bool** reads true from any nonzero byte and writes either 0 or 1. A mapped bit write preserves the other bits in the byte. Integer types support signed and unsigned 8-, 16-, 32- and 64-bit values, and floats use IEEE 754 `F32` or `F64`.

Numeric fields can use little or big endian. **Swap bytes within words** exchanges the two bytes of each 16-bit word. **Reverse word order** exchanges the order of the 16-bit words while preserving the byte order inside each word. Reading applies the swap before interpreting endianness. Writing reverses that process. **Utf8** uses a fixed byte length, reads up to the first NUL and pads shorter entries with zeros. Use the vendor's documented format for any length-prefixed string.

For outputs, define **Named output mappings** in Mappings, then open **Outputs → Stage typed output values**. Start with a full hex buffer or explicitly stage a zero-filled one. Enter a value and select **Stage**. The staged hex and typed readbacks show the same buffer. Connecting as owner sends that buffer immediately after connection. For an open output connection, authorize the staged bytes and select **Apply staged outputs**. Configuration data uses the separate hex field and takes effect on reconnect.

If the selected EDS profile declares a supported input layout, expand **Mappings → EDS input mapping suggestions** to review and add named inputs. For an owner profile with a supported O→T layout, use **EDS output mapping suggestions** to add named fields for typed staging. Both cover declared one-bit BOOL members and supported byte-aligned CIP types, including fields inside referenced `AssemN` layouts. Review byte and bit offsets, scaling and byte order against the device documentation. Select new inputs explicitly for CSV logging. Stage new output values from **Outputs**. The [mapped loopback profile](samples/mapped-loopback.toml) shows the mapping syntax and selection.

### Preview an input payload

Open **Mappings → Preview input payload** while offline. Paste the assembly payload as space-separated hex bytes. Use the configured input size for fixed-size profiles or a length within the configured bounds for variable-size profiles. Exclude sequence and Run/Idle headers. For a previous CLI capture, copy the `last_input_hex` value from `capture.toml`. The preview shows each named input's byte offset, source bytes, decoded value, and whether it is included in CSV. With no named inputs, it shows the primary `value` field.

The `decode-input` command runs the same check and prints TOML. Values are represented as text to preserve full-width integers and the displayed float and string values. The command loads the profile and decodes the supplied bytes offline.

```powershell
.\target\release\eipmaster-cli.exe decode-input samples\mapped-loopback.toml "01 02 03 04"
```

### Capture and join CSV

Start capture before or during a connection. **Log all mapped inputs** includes every named input. Turn it off to choose columns using each field's **CSV** checkbox. **Every packet** writes one row per accepted forward-sequence input packet. **On change** writes the first packet of each connection and subsequent packets when any logged field changes. A written row contains all selected columns. Floats are compared by their IEEE bit patterns and text is compared up to the first NUL.

The timestamp uses the monotonic clock immediately after receive. The CSV includes the UTC capture start, elapsed microseconds, sample index, connection generation and packet sequences. A profile with no named inputs writes the primary selection to the `value` column. The app still accepts older `[[capture_fields]]` tables. New profiles use `[[input_fields]]` and optionally `log_fields` to restrict columns. Omit `log_fields` to include every mapped input. Set capture policy before the connection or capture starts.

```toml
capture_mode = "on_change"
log_fields = ["status_word"]

[[input_fields]]
name = "status_word"

[input_fields.selection]
offset = 0
kind = "U16"
big_endian = false
```

Set either rotation limit to zero to disable it. Each part has the same UTF-8 CSV header. Keep capture armed during a reconnect to retain the UTC origin and sample index. The generation column marks the new connection. Select **Stop capture and flush** to drain the queue.

Startup timing separates the Forward_Open exchange from the first successful O-to-T socket send, the first datagram received on the I/O socket, and the first valid T-to-O input. The three I/O timings use the end of the exchange as their reference. The first datagram may be malformed or from another sender. The GUI displays these timings, and GUI and CLI capture reports save them in microseconds under `startup_timing` for each reported attempt. A rejected Forward_Open records the exchange time. Missing events are omitted from the report. The measurements use the scanner host's monotonic clock at socket calls and do not measure wire time.

When input times out, `receive_timeout` records the successful O-to-T socket sends observed during the silence. It also records the last and longest gaps between receive checks in that period. For a first-input timeout the send count covers cyclic startup, and receive-check timing starts with the receive loop. A long check gap can include time in a socket wait or time the receive thread spent off CPU. Use a packet trace to verify packet delivery.

Use `cyclic_io` in a run report to match a connection to a packet trace. It records the bound scanner UDP address and port, the O-to-T destination used for sends, the source of the first accepted T-to-O packet, and both connection IDs from Forward_Open. The GUI shows the IDs in hex. The input source may use a different port from the output destination and is omitted until valid input arrives. These are the scanner's socket endpoints. The qualification link label describes the setup entered by the operator.

The live panel separates requested RPIs, Forward_Open actual intervals and socket timing. Spacing percentiles use exact microsecond buckets through 32,767 µs and round longer values up by less than 0.4%. The longest gap is measured directly. Within each connection attempt, each direction reports the elapsed span from its first to its last packet and counts observed intervals at or above two and four times its Forward_Open interval. The four-times count is also included in the two-times count. These counters describe socket timing and are separate from sequence gaps and CSV loss. Terminal watchdog silence is reported separately. The observed packet rate divides the interval count by the first-to-last packet span. Each direction reports packets per second and its percentage of the corresponding rate from Forward_Open.

Capture stats separate intentionally skipped unchanged packets, sequence gaps, duplicates, late and invalid packets, sender deadline skips, local buffer overruns and disk errors. The device panel shows the terminal silence and threshold when valid input times out. A local overrun leaves a gap in the sample indexes. The queue reserves space up front for packet snapshots. Increasing its sample capacity increases memory use.

Set **Stop after seconds (0 = manual)** in **Logging** to arm a timed recording of up to 3,600 seconds. The timer starts with the first valid input after arming and includes time spent reconnecting. The recorder accepts packets before the deadline, then the GUI flushes the queue. **Disconnect** is a separate control. The GUI saves the setting as `[app].gui_capture_seconds`. The CLI uses the duration in its command.

For a timed GUI bench run, start CSV capture before connecting. When the timer stops the capture, disconnect and wait for the final connection state, then select **Save run report**. For a manual stop, select **Stop capture and flush** before saving. Timed reports record the requested duration and whether it was reached. They also count post-deadline packets that reached the recorder before it detached. The app creates a `-report.toml` file beside the CSV parts. It records the adapter identity, requested and actual intervals, spacing, transport errors, Forward_Close outcome, and CSV counts. Saving a report preserves any file already at that path.

Use `tools/review_gui_qualification.py` to check the four saved GUI qualification reports and their CSV parts and produce a combined JSON result. [Review the GUI qualification runs](docs/OPERATIONS.md#review-saved-gui-qualification-runs)

After the CSV writer flushes successfully, the GUI and CLI reports include `field_summaries` for each logged column. Each summary preserves the assembly selection, first and last saved values, and finite numeric minimum and maximum across all CSV parts. It counts changes between adjacent saved rows within each connection generation. Values are stored as text to preserve the CSV cell values and the full range of unsigned integers.

The GUI report's `[[attempts]]` entries cover the full lifetime of each connection that overlapped the capture, in generation order. Match the attempt's `generation` to `connection_generation` in the CSV. The `[connection]` section repeats the latest attempt. The `[capture]` section totals the CSV counts across all parts and records the range of connection generations while CSV was armed.

### CLI

The console executable uses the same EDS importer, scanner and CSV writer as the GUI. `eds` lists declared device identity, imported profiles, resolved settings, assembly definition widths, available input, output and configuration fields, and unsupported features offline. `validate` checks a TOML profile offline and optionally compares it to one EDS connection profile. It reports connection validity and capture configuration separately. `decode-input` previews mapped values from a supplied payload. `identity` binds to the local IPv4 address and reads the adapter's CIP Identity Object. Add `--eds <vendor.eds>` to compare the readback with the EDS. `capture` checks the expected decimal vendor, device type and product code in the same session before Forward_Open. Use a verified input-only TOML profile with zero output and configuration bytes. The new capture directory's parent must already exist.

```powershell
.\target\release\eipmaster-cli.exe eds samples\loopback.eds
.\target\release\eipmaster-cli.exe validate samples\loopback.toml samples\loopback.eds Connection1
.\target\release\eipmaster-cli.exe identity 127.0.0.1 127.0.0.1 --eds samples/loopback.eds
.\target\release\eipmaster-cli.exe capture samples\loopback.toml .\.local\console-capture 10 0:12:1
```

Start `python tools/loopback_adapter.py .local/adapter.json` in another console before each localhost `identity` or `capture` example. Create `.local` first if needed. For a bench run, pass the verified adapter and NIC addresses to `identity` and use the corresponding TOML profile for `capture`. The CLI uses the profile's buffer capacity, rotation limits and scheduler when present, and its explicit output directory argument takes precedence. Append the decimal serial number as a fourth field in the expected identity when you need to pin a particular unit. CSV records the requested interval starting with the first accepted packet. Packets at or after the cutoff are counted as `after_capture_deadline` while the connection stops. Results are printed as TOML and saved to `capture.toml` beside the CSV. The `accepted` count, spacing, and last input payload describe the connection. The `seen`, `written`, and field summaries describe the recording window. It separates requested and actual intervals, socket spacing, sequence gaps, skipped send slots, unchanged samples and CSV overruns. A successful capture requires a matching Forward_Close reply on its final connection. The `forward_close` table separates confirmed, rejected, and unconfirmed closes from receive timeouts and earlier connection errors. A failed or incomplete capture returns a nonzero exit code. On Windows, press **Ctrl+C** or **Ctrl+Break** in the running console to stop. The CLI requests Forward_Close, flushes pending CSV rows, writes `interrupted = true` in the capture report, and exits with code 130. Review the loss counters after a completed capture. A `receive_timeout` table records whether the scanner was still waiting for its first valid packet, how long valid input was absent, the watchdog threshold, and the most recent datagram age and valid sequence when available. The terminal silence is separate from packet-spacing percentiles.

For headless recovery, set `auto_reconnect = true` in the profile's `[app]` table. The CLI verifies the requested vendor, device type, and product code on the first session and pins its serial number for retries. The original capture deadline includes reconnect time. The report totals counters across attempts and includes an `[[attempts]]` entry with actual intervals and observed spacing for each generation. Top-level actual intervals, spacing, and send timing refer to the final attempt. If the deadline expires during an outage, the CLI reports the incomplete capture and exits nonzero.

Use the capture prefix shown in the GUI to join the parts in order after stopping capture.

```powershell
python tools/join_capture.py 'captures/capture-<UTC-prefix>' joined.csv
```

Use `--report` with a stopped capture's `capture.toml` or GUI `-report.toml`. For qualification, use the individual trial's capture report. Omit the output path to verify the parts without writing a joined file.

```powershell
python tools/join_capture.py 'captures/capture-<UTC-prefix>' --report captures/capture.toml
python tools/join_capture.py 'captures/capture-<UTC-prefix>' joined.csv --report captures/capture.toml
```

Report checking compares the prefix name, written row count, and the saved start time, part count, and first and last field values when available. It counts logged connection generations and reconciles sample-index gaps with recorded buffer overruns. If verification fails, the command discards any partial join it created.

Add `--timing` to a report check to print JSON with p50, p95, p99 and longest saved-row spacing per connection generation. The JSON includes requested RPI, Forward_Open intervals, and socket diagnostics from the run report. Use the GUI's `-report.toml` file in the same way. [Interpret the timing audit](docs/OPERATIONS.md#audit-saved-capture-timing)

Run the simulator using the real GUI and a timed CSV capture. Use a new output directory on each run.

```powershell
python tools/benchmark.py .\target\release\assembly-scanner.exe .\.local\loopback-results --full
```

To exercise a custom profile against a localhost fixture, pass its TOML file as the last argument. This mode uses loopback IPv4 for both endpoints and requires an input-only profile without writes.

```powershell
.\target\release\assembly-scanner.exe --loopback-benchmark deadline .\.local\custom-run .\.local\profile.toml
```

### Connect other software

Enable one or more read-only feeds in the **Integration** tab. The same settings work in a saved TOML profile used by CLI `capture` or `serve`. Use `serve` to run the feeds headlessly without creating CSV files. Use a distinct HTTP port, MQTT topic, and shared-memory name for each device. Feeds start with the scanner session and keep their sample indexes across automatic reconnects. They close when the session ends. The scanner copies accepted input into a bounded queue. HTTP, MQTT, shared memory, and CSV processing run off the cyclic receive thread. [Headless feed setup](docs/OPERATIONS.md#run-feeds-headlessly)

```toml
[app.integration]
http_port = 8765
shared_memory = "bench"

[app.integration.mqtt]
broker = "127.0.0.1"
port = 1883
topic = "bench/scanner/samples"
period_ms = 100
```

Omit any transport to leave it disabled. The sample index starts at 1 for each stream, including unchanged input values. `stream_start_utc_us` identifies the stream and is a Unix timestamp in microseconds. Add `elapsed_us` to it for a receive time estimate anchored to the host clock. The `generation` identifies the Class 1 connection. An `active_generation` of zero means cyclic I/O is inactive. Compare the sample generation to the active generation and check the sample age when consuming latest values.

**HTTP API** binds to `127.0.0.1` and accepts read-only requests from local processes. `GET /v1/status` returns the current generation and integration counters. `GET /v1/latest` returns the latest sample and its age. `GET /v1/samples?after=123` returns up to 64 retained samples after index 123. Continue with the last index received. The newest 1,024 dispatched samples are retained. Compare indexes and `oldest_sample_index` to detect missed history, and reset the cursor when `stream_start_utc_us` changes. Each sample includes raw `payload_hex`, both packet sequence fields, and a `values` object with decoded values as strings. All named input fields are exported, independently of CSV column selection.

`GET /v1/connection` reports the identity, state, Forward_Open triad, requested and negotiated intervals, observed timing, watchdog, and close outcome for the latest Class 1 generation. The response also retains the preceding generation through a reconnect. [Connection diagnostics contract](docs/OPERATIONS.md#inspect-a-live-class-1-connection)

The HTTP feed serves up to four readers concurrently and keeps a bounded queue for bursts. Clients can retry a busy response with their usual backoff. [HTTP reader limits](docs/OPERATIONS.md#use-concurrent-http-readers)

**MQTT** publishes the same sample JSON to the configured topic. At each configured period it takes the latest new sample from the active generation. It uses MQTT 3.1.1 over TCP with QoS 0 and retain disabled. Use a trusted listener, such as a local broker that bridges to remote consumers over TLS. Treat the publish rate as an upper bound. Compare indexes for freshness and use CSV or the HTTP cursor when you need every available packet.

**Shared memory** is a Windows snapshot of the latest raw input. Open `Local\EthernetIPWorkbench.bench.data` with read access and `Local\EthernetIPWorkbench.bench.lock` with synchronization and mutex release access. Replace `bench` with the configured name. Acquire the mutex, copy the 573-byte view, and release it promptly. If the wait reports an abandoned mutex, release it and discard that snapshot. Reopen the objects after a manual session ends and close old handles before restarting the scanner with the same name. Check timestamps for freshness if the scanner exits unexpectedly. `tools/test_integration.py` includes an independent Python reader.

| Byte offset | Little-endian value |
|---:|---|
| 0 | 8 ASCII bytes `EIPWB001` |
| 8 | `i64` stream start Unix microseconds |
| 16, 24, 32, 40 | `u64` sample index, sample generation, active generation, elapsed microseconds |
| 48, 52 | `u32` packet sequence, `u16` CIP sequence |
| 54, 56 | `u16` input assembly, `u16` payload length |
| 58 | 6 reserved bytes |
| 64 | Up to 509 payload bytes |

Integration queue drops, MQTT errors, and shared-memory lock misses are counted separately from UDP sequence gaps and CSV buffer overruns. Shared memory and MQTT are latest-value feeds. HTTP history provides bounded catch-up. Try `curl.exe http://127.0.0.1:8765/v1/latest` while the session is running.

The .NET 8 C# example emits JSON lines from HTTP latest values, retained HTTP history, or Windows shared memory. The history mode advances by sample index and reports gaps at the retention boundary. The Windows bundle includes its source and localhost verification script. [C# feed reader](examples/dotnet/README.md)

The C# MQTT example subscribes to the feed's exact topic, checks sample freshness, and resubscribes when the broker connection drops. [C# MQTT feed reader](examples/dotnet-mqtt/README.md)

Compare CSV timing with all three feeds active and disabled using the Windows localhost benchmark. It alternates run order and retains the scanner, simulator, and consumer measurements for each pair. [Benchmark the software feeds](docs/OPERATIONS.md#benchmark-feeds-on-localhost)

### Run the headless bench sequence

`qualify` uses an input-only profile and a verified decimal `vendor:type:product:serial`. It checks the identity in the same TCP session before every Forward_Open. It runs 15 seconds at 8 ms, followed by three 60-second captures at 1 ms. Each run sets both directional RPIs, records every valid packet, and uses a fresh connection. The source profile is preserved.

```powershell
$profile = '.\.local\bench-input.toml'
$expected = Read-Host 'Verified decimal vendor:type:product:serial'
.\target\release\eipmaster-cli.exe qualify $profile .\.local\bench-direct-01 direct $expected
```

Use `direct` or `switched` to record the path you connected and keep the results in separate new directories. Use `loopback` with two loopback addresses for a simulator. Only the loopback mode accepts an optional final duration for quick checks.

The new directory contains the effective profiles, each run's CSV and capture report, and `qualification.toml`. The summary records the active run and saves each result as it completes. A short or rejected baseline stops the sequence, as does a baseline RPI mismatch. Loss observed during a completed baseline is recorded and the 1 ms trials continue. An identity or disk error, a rejected Forward_Close, or an unconfirmed close stops further trials. Exit code zero requires all four runs to finish cleanly, negotiate the requested intervals, and report zero packet anomalies or lost samples. Sender deadline skips and spacing are reported separately. A console interrupt stops the active run, prevents further trials, and saves an interrupted qualification receipt. These are headless results. [Physical GUI acceptance](VERIFICATION.md#physical-bench-acceptance) has its own test conditions.

## Documentation and Codex skill

Use the [operations guide](docs/OPERATIONS.md) for EDS/manual setup, profile keys, mapped values, headless capture, software consumers and troubleshooting. The [development guide](docs/DEVELOPMENT.md) maps behavior to source, tests and packaging.

Future repository chats start from [AGENTS.md](AGENTS.md) and the tracked [ethernetip-workbench skill](.agents/skills/ethernetip-workbench/SKILL.md). Use the [bench handoff](.agents/skills/ethernetip-bench-handoff/SKILL.md) to prepare a physical run or review its evidence, and [change verification](.agents/skills/ethernetip-change-verification/SKILL.md) to select local checks after a change. To make the main skill discoverable from other workspaces, install its local entry point.

~~~powershell
python tools/install_skill.py
~~~

New chats can use $ethernetip-workbench. The installer points to the current checkout or extracted bundle. Rerun it from the new location after moving the application. It also supports --destination for a custom skill directory.

## Verification

Run the Rust tests and the loopback harness on Windows. The [verification notes](VERIFICATION.md) describe the upstream crate review, simulator timing and physical acceptance procedure.
The CLI functional check defaults to an 8 ms RPI. Pass `--rpi-us 1000` to exercise the same cases at 1 ms. The GUI harness accepts `--dual-only` to run two independent loopback adapters and stall one while the other continues recording.

```powershell
cargo +stable-x86_64-pc-windows-msvc test --locked --release
python tools/test_cli.py .\target\release\eipmaster-cli.exe .\.local\cli-check
python tools/test_cli.py .\target\release\eipmaster-cli.exe .\.local\qualification-check --qualification
python tools/test_recovery.py .\target\release\eipmaster-cli.exe .\.local\recovery-check
```

On Windows 11 build 26100 or later, run `python tools/test_interrupt.py .\target\release\eipmaster-cli.exe .\.local\interrupt-check` to exercise real console signals without opening a window.

See the [hardware compatibility matrix](docs/HARDWARE_COMPATIBILITY.md) for historical bench results, software adapter coverage, and the fields to record on a new bench run.

The [independent OpENer compatibility check](VERIFICATION.md#opener-compatibility) builds a pinned software adapter and runs a headless 60-second input-only capture using the upstream EDS. A separate [Exclusive Owner check](VERIFICATION.md#routed-class-1-exclusive-owner) verifies direct staged-output readback on OpENer and routed ownership on a simulated bridge.

## Roadmap

The [roadmap](ROADMAP.md) tracks the single-device preview, multiple adapters, and device compatibility. GitHub milestones link the work and its acceptance criteria.

## Maintainers

[votecoffee](https://github.com/votecoffee)

## Contributing

Use the [issue tracker](https://github.com/votecoffee/EthernetIPWorkbench/issues) for reproducible bugs and feature requests. Include the Windows build, the requested and actual intervals, and sanitized logs or a loopback reproduction when reporting a connection issue.

The hardware compatibility matrix and its per-run evidence format were inspired by Sergio Gallegos’s [hardware compatibility and test program in rust-ethernet-ip](https://github.com/sergiogallegos/rust-ethernet-ip/blob/2a0b28f7982b403543896e0dc99437594bb33c2e/docs/HARDWARE_COMPATIBILITY.md).

Thanks to Sergio Gallegos and the rust-ethernet-ip contributors for the [benchmark reporting practices](https://github.com/sergiogallegos/rust-ethernet-ip/blob/2a0b28f7982b403543896e0dc99437594bb33c2e/docs/HARDWARE_COMPATIBILITY.md#performance-characterization) that informed the GUI qualification summary.

Sergio Gallegos’s rust-ethernet-ip project also informed two Codex workflows. We adapted its operator handoff and evidence review for Class 1 bench qualification, and its test selection by changed surface for our Windows CLI, GUI and software interfaces. [Upstream hardware validation handoff](https://github.com/sergiogallegos/rust-ethernet-ip/blob/2a0b28f7982b403543896e0dc99437594bb33c2e/.agents/skills/hardware-validation-handoff/SKILL.md) · [Upstream code change verification](https://github.com/sergiogallegos/rust-ethernet-ip/blob/2a0b28f7982b403543896e0dc99437594bb33c2e/.agents/skills/code-change-verification/SKILL.md)

Sergio Gallegos’s work on packing encoded CIP requests with a configurable size budget and accounting for Unconnected Send overhead informed our saved-read batching. [Upstream batch configuration](https://github.com/sergiogallegos/rust-ethernet-ip/blob/2a0b28f7982b403543896e0dc99437594bb33c2e/src/client/batch_exec.rs#L299-L315) · [Upstream packet packing implementation](https://github.com/sergiogallegos/rust-ethernet-ip/blob/2a0b28f7982b403543896e0dc99437594bb33c2e/src/client/batch_exec.rs#L378-L438)

## License

[MIT © votecoffee](LICENSE)
