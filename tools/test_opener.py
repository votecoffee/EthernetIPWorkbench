"""Build the pinned OpENer sample adapter and test Class 1 input-only capture on Windows."""
import argparse
from contextlib import contextmanager
from io import BytesIO
from ipaddress import IPv4Address
import json
from pathlib import Path
import socket
import struct
import subprocess
import sys
import threading
import time
import tomllib
import zipfile

from join_capture import METADATA, parts_for, rows
from loopback_adapter import io_packet, recv_exact, rr_items, rr_reply, sockaddr

HERE = Path(__file__).resolve().parent
UPSTREAM = "0e1ab7ee5c272950c0dc8daf7793008d7a518912"
FILE_OBJECT_UPSTREAM = "536065602dedf36cc19e1ed57ee5c932d841074c"
ADAPTER = "127.0.0.2"
PROFILE = HERE.parent / "samples" / "opener-loopback.toml"
READY = "OpENer loopback ready"


def adapt_shared_io_for_windows_fixture(ports):
    """Keep the fixture's single shared UDP handle alive across per-path closes."""
    def replace_once(path, old, new):
        original = path.read_bytes()
        if b"\r\n" in original:
            old, new = (part.replace(b"\n", b"\r\n") for part in (old, new))
        if original.count(old) != 1:
            raise RuntimeError(f"Review the pinned Windows shared I/O fixture patch for {path.name}")
        path.write_bytes(original.replace(old, new))

    replace_once(ports / "networkhandler.h",
                 b"#define OPENER_SOCKET_WOULD_BLOCK EWOULDBLOCK",
                 b"#define OPENER_SOCKET_WOULD_BLOCK WSAEWOULDBLOCK")
    handler = ports / "generic_networkhandler.c"
    replace_once(handler, b"EipStatus NetworkHandlerInitialize(void) {",
                 b"EipStatus NetworkHandlerInitialize(void) {\n"
                 b"  g_network_status.udp_io_messaging = kEipInvalidSocket;")
    replace_once(handler, b"int CreateUdpSocket(void) {",
                 b"int CreateUdpSocket(void) {\n"
                 b"  if(g_network_status.udp_io_messaging != kEipInvalidSocket) {\n"
                 b"    return g_network_status.udp_io_messaging;\n  }")
    replace_once(handler, b"EipStatus NetworkHandlerFinish(void) {",
                 b"EipStatus NetworkHandlerFinish(void) {\n"
                 b"  CloseUdpSocket(g_network_status.udp_io_messaging);\n"
                 b"  g_network_status.udp_io_messaging = kEipInvalidSocket;")
    connection = ports.parent / "cip/cipioconnection.c"
    old = b"""  if(kEipInvalidSocket !=
     connection_object->socket[kUdpCommuncationDirectionConsuming]) {
    CloseUdpSocket(connection_object->socket[kUdpCommuncationDirectionConsuming]);
  }

  if(kEipInvalidSocket !=
     connection_object->socket[kUdpCommuncationDirectionProducing]) {
    CloseUdpSocket(connection_object->socket[kUdpCommuncationDirectionProducing]);
  }"""
    replace_once(connection, old, b"  /* The Windows loopback fixture owns the shared UDP socket. */")


def build_adapter(checkout, root, *, shared_io_fixture=False, tcp_port=44818, dlr=False, file_object=None):
    archive = subprocess.check_output(
        ["git", "-C", checkout, "archive", "--format=zip", UPSTREAM],
        creationflags=subprocess.CREATE_NO_WINDOW,
    )
    source = root / "upstream"
    with zipfile.ZipFile(BytesIO(archive)) as bundle:
        bundle.extractall(source)
    if file_object is not None:
        archive = subprocess.check_output(
            ["git", "-C", file_object, "archive", "--format=zip", FILE_OBJECT_UPSTREAM],
            creationflags=subprocess.CREATE_NO_WINDOW,
        )
        with zipfile.ZipFile(BytesIO(archive)) as bundle:
            bundle.extractall(source / "source/src/cip_objects/OpENerFileObject")
    ports = source / "source/src/ports"
    main = HERE / "fixtures/opener_loopback.c"
    launcher = main.read_bytes()
    if dlr:
        # The pinned revision's global DLR option does not compile on Windows.
        # Initialize its unmodified DLR object from the loopback launcher.
        launcher = b"#define WORKBENCH_DLR_FIXTURE 1\n" + launcher
    (ports / "WIN32/main.c").write_bytes(launcher)

    handler = ports / "generic_networkhandler.c"
    data = handler.read_bytes()
    wildcard = b".sin_addr.s_addr = htonl(INADDR_ANY)"
    if data.count(wildcard) != 2:
        raise RuntimeError("Review OpENer socket bindings before running the adapter")
    data = data.replace(wildcard, b".sin_addr.s_addr = g_network_status.ip_address")
    if tcp_port != 44818:
        # The routed fixture listens at 44818 and relays to this private TCP port.
        tcp = b"  /* bind the new socket to port 0xAF12 (CIP) */"
        udp = b"  if( ( bind( g_network_status.udp_unicast_listener,"
        assert data.count(tcp) == data.count(udp) == 1
        newline = b"\r\n" if b"\r\n" in data else b"\n"
        data = data.replace(tcp, f"  my_address.sin_port = htons({tcp_port});".encode("ascii") + newline + tcp)
        data = data.replace(udp, b"  my_address.sin_port = htons(kOpenerEthernetPort);" + newline + udp)
    handler.write_bytes(data)
    if shared_io_fixture:
        adapt_shared_io_for_windows_fixture(ports)

    build = root / "build"
    log = root / "build.log"
    configure = ["cmake", "-S", source / "source", "-B", build, "-G", "Visual Studio 17 2022", "-A", "x64",
                 "-DOpENer_PLATFORM=WIN32", "-DCMAKE_C_STANDARD=11", "-DOpENer_TRACES=ON"]
    commands = [configure]
    if file_object is not None:
        configure.append("-DOpENer_CIP_OBJECT_CIP_FILE_OBJECT=ON")
        # OpENer's second configure applies the additional-object cache to the core.
        commands.append(configure)
    commands.append(["cmake", "--build", build, "--config", "Release", "--parallel", "8"])
    with log.open("xb") as stream:
        for command in commands:
            proc = subprocess.run(command, stdout=stream, stderr=subprocess.STDOUT,
                                  creationflags=subprocess.CREATE_NO_WINDOW, timeout=180)
            if proc.returncode != 0:
                raise RuntimeError(f"OpENer build failed. See {log}")
    return build / "src/ports/WIN32/Release/OpENer.exe", source / "data/opener_sample_app.eds"


@contextmanager
def run_adapter(exe, root, *, tcp_port=44818):
    for kind, port in [(socket.SOCK_STREAM, tcp_port), (socket.SOCK_DGRAM, 44818), (socket.SOCK_DGRAM, 2222)]:
        with socket.socket(socket.AF_INET, kind) as check:
            check.setsockopt(socket.SOL_SOCKET, socket.SO_EXCLUSIVEADDRUSE, 1)
            check.bind((ADAPTER, port))
    log = root / "adapter.log"
    with log.open("xb") as stream, subprocess.Popen(
        [exe], cwd=root, stdin=subprocess.PIPE, stdout=stream, stderr=subprocess.STDOUT,
        creationflags=subprocess.CREATE_NO_WINDOW,
    ) as adapter:
        try:
            deadline = time.monotonic() + 5
            while READY not in log.read_text(encoding="utf-8", errors="replace"):
                if adapter.poll() is not None or time.monotonic() >= deadline:
                    raise RuntimeError(f"OpENer did not start. See {log}")
                time.sleep(0.05)
            yield log
        finally:
            if adapter.poll() is None:
                try:
                    adapter.communicate(b"\n", timeout=5)
                except subprocess.TimeoutExpired:
                    adapter.kill()
                    adapter.wait(timeout=5)
        if adapter.returncode != 0:
            raise RuntimeError(f"OpENer exited with code {adapter.returncode}. See {log}")


def call(cli, root, label, *args, timeout=10):
    result = subprocess.run([cli, *args], capture_output=True, timeout=timeout,
                            creationflags=subprocess.CREATE_NO_WINDOW)
    (root / f"{label}.toml").write_bytes(result.stdout)
    if result.returncode != 0:
        (root / f"{label}.stderr.txt").write_bytes(result.stderr)
        raise RuntimeError(f"{label} exited with code {result.returncode}. See {root}")
    return tomllib.loads(result.stdout.decode("utf-8"))


def check_capture(report, seconds):
    assert report["state"] == "Closed" and report["duration_reached"]
    assert report["forward_close"] == {"outcome": "confirmed"}
    assert report["input_assembly"] == 100 and report["input_size"] == 32
    assert report["last_input_hex"] == bytes(range(32)).hex(" ").upper()
    assert all(report[key] == 30000 for key in (
        "requested_ot_us", "requested_to_us", "actual_ot_us", "actual_to_us",
    ))
    assert not any(report[key] for key in ("timeouts", "invalid", "buffer_overruns"))
    assert "disk_error" not in report
    parts = parts_for(Path(report["csv_prefix"]))
    samples = list(rows(parts, METADATA + ["first_word_le", "last_word_be"]))
    assert len(samples) == report["written"] == report["seen"] >= seconds * 30
    after_deadline = report["after_capture_deadline"]
    assert report["accepted"] == report["seen"] + after_deadline
    assert seconds <= 10 or len(parts) > 1
    assert all((int(row[2]), int(row[3]), int(row[6]), int(row[7])) ==
               (index, 1, 0x03020100, 0x1C1D1E1F) for index, row in enumerate(samples))
    elapsed = [int(row[1]) for row in samples]
    assert elapsed[-1] - elapsed[0] <= seconds * 1_000_000
    gaps = sorted(later - earlier for earlier, later in zip(elapsed, elapsed[1:]))
    receive = report["receive_spacing"]
    assert receive["intervals"] == len(gaps) + after_deadline
    if after_deadline == 0:
        assert abs(receive["max_us"] - gaps[-1]) <= 1
        for pct in (50, 95, 99):
            expected = gaps[(len(gaps) * pct + 99) // 100 - 1]
            # CSV elapsed times are truncated separately. The coarse histogram rounds upward.
            assert expected - 1 <= receive[f"p{pct}_us"] <= expected + expected // 256 + 1
    print(f"{len(samples)} rows in {len(parts)} parts, {report['sequence_gaps']} sequence gaps, "
          f"{report['buffer_overruns']} overruns")
    print(f"Receive spacing (µs) {receive}")
    print(f"Send spacing (µs) {report['send_spacing']}")
    return samples


def check_identity_discovery_tcp(cli, adapter, root):
    root.mkdir()
    results = []
    with run_adapter(adapter, root):
        for name, flags in (("udp", []), ("tcp", ["--tcp"])):
            result = subprocess.run([cli, "discover", "127.0.0.1", ADAPTER, *flags],
                                    capture_output=True, timeout=10, creationflags=subprocess.CREATE_NO_WINDOW)
            (root / f"{name}.json").write_bytes(result.stdout)
            assert result.returncode == 0 and not result.stderr, (result.stdout, result.stderr)
            report = json.loads(result.stdout)
            assert report["transport"] == name and report["invalid_replies"] == 0
            device, = report["devices"]
            assert device["source"] == f"{ADAPTER}:44818"
            results.append(device)
    assert results[0] == results[1]
    assert results[0]["identity"]["serial"] == 123456789
    print("OpENer returned identical ListIdentity data over UDP and TCP.")


def check_list_services(cli, adapter, root):
    root.mkdir()
    with run_adapter(adapter, root):
        for name, flags in (("udp", []), ("tcp", ["--tcp"])):
            result = subprocess.run([cli, "list-services", ADAPTER, "127.0.0.1", *flags],
                                    capture_output=True, timeout=10, creationflags=subprocess.CREATE_NO_WINDOW)
            (root / f"{name}.json").write_bytes(result.stdout)
            assert result.returncode == 0 and not result.stderr, (result.stdout, result.stderr)
            report = json.loads(result.stdout)
            assert (report["adapter_ip"], report["local_ip"], report["transport"]) == (
                ADAPTER, "127.0.0.1", name,
            )
            item, = report["services"]
            assert item["type_id"] == 0x0100
            assert item["communications"] == {
                "name": "Communications", "protocol_version": 1, "capability_flags": 0x0120,
                "cip_over_tcp": True, "cyclic_io_over_udp": True,
            }
    print("OpENer returned identical advertised capabilities over UDP and TCP.")


def check_explore(cli, adapter, root, identity, seconds):
    root.mkdir()
    keyed = root / "keyed-large.toml"
    key = {
        "vendor": identity["vendor"], "device_type": identity["device_type"],
        "product": identity["code"], "major": identity["major"], "minor": identity["minor"],
    }
    keyed.write_text(
        "large_forward_open = true\n" + PROFILE.read_text(encoding="utf-8") +
        "\n[electronic_key]\n" + "".join(f"{field} = {value}\n" for field, value in key.items()),
        encoding="utf-8",
    )
    with run_adapter(adapter, root):
        for label, args in [
            ("discovery", ["discover", "127.0.0.1", ADAPTER]),
            ("read-product", ["read", ADAPTER, "127.0.0.1", "1", "1", "7"]),
        ]:
            result = subprocess.run([cli, *args], capture_output=True, check=True, timeout=6,
                                    creationflags=subprocess.CREATE_NO_WINDOW)
            (root / f"{label}.json").write_bytes(result.stdout)
        expected = ":".join(str(identity[field]) for field in ("vendor", "device_type", "code", "serial"))
        report = call(cli, root, "result", "capture", keyed, root / "capture",
                      str(seconds), expected, timeout=seconds + 15)
    discovery = json.loads((root / "discovery.json").read_bytes())
    device, = discovery["devices"]
    assert device["identity"]["serial"] == identity["serial"]
    assert json.loads((root / "read-product.json").read_bytes())["decoded"] == identity["name"]
    check_capture(report, seconds)
    print("OpENer discovery, explicit product-name read and keyed Large Forward_Open passed.")

    assert key["minor"] > 1
    key["minor"] -= 1
    older_key = PROFILE.read_text(encoding="utf-8") + "\n[electronic_key]\n" + "".join(
        f"{field} = {value}\n" for field, value in key.items())
    compatible = root / "compatible-older"
    compatible.mkdir()
    profile = compatible / "profile.toml"
    profile.write_text(older_key + "compatible = true\n", encoding="utf-8")
    with run_adapter(adapter, compatible):
        report = call(cli, compatible, "result", "capture", profile, compatible / "capture",
                      str(seconds), expected, timeout=seconds + 15)
    assert report["identity"] == identity
    check_capture(report, seconds)

    exact = root / "exact-older"
    exact.mkdir()
    profile = exact / "profile.toml"
    profile.write_text(older_key, encoding="utf-8")
    with run_adapter(adapter, exact):
        rejected = subprocess.run([cli, "capture", profile, exact / "capture", str(seconds), expected],
                                  capture_output=True, timeout=seconds + 15,
                                  creationflags=subprocess.CREATE_NO_WINDOW)
    (exact / "result.toml").write_bytes(rejected.stdout)
    document = tomllib.loads(rejected.stdout.decode("utf-8"))
    assert rejected.returncode == 1 and document["identity"] == identity
    assert document["cip_error"] == "CIP general 0x01, extended [0x0116]"
    assert document["written"] == document["sent"] == 0 and "cyclic_io" not in document
    print(f"OpENer {key['major']}.{identity['minor']} accepted compatible {key['major']}.{key['minor']} "
          "and rejected the same revision in exact mode.")


def check_default_unicast(cli, adapter, root, identity, seconds):
    root.mkdir()
    profile = root / "default-unicast.toml"
    profile.write_text("default_unicast_port = true\n" + PROFILE.read_text(encoding="utf-8"),
                       encoding="utf-8")
    expected = ":".join(str(identity[field]) for field in ("vendor", "device_type", "code", "serial"))
    with run_adapter(adapter, root):
        report = call(cli, root, "result", "capture", profile, root / "capture",
                      str(seconds), expected, timeout=seconds + 15)
    check_capture(report, seconds)
    endpoints = report["cyclic_io"]
    assert report["default_unicast_port"]
    assert endpoints["local_udp"] == "127.0.0.1:2222"
    assert endpoints["output_destination"] == endpoints["first_input_source"] == f"{ADAPTER}:2222"
    print("OpENer used the default UDP ports for both directions.")


def check_multicast(cli, adapter, root, identity, seconds):
    root.mkdir()
    profile = root / "multicast.toml"
    profile.write_text("input_multicast = true\n" + PROFILE.read_text(encoding="utf-8"),
                       encoding="utf-8")
    expected = ":".join(str(identity[field]) for field in ("vendor", "device_type", "code", "serial"))
    with run_adapter(adapter, root):
        report = call(cli, root, "result", "capture", profile, root / "capture",
                      str(seconds), expected, timeout=seconds + 15)
    check_capture(report, seconds)
    endpoints = report["cyclic_io"]
    group, port = endpoints["input_multicast_destination"].split(":")
    assert IPv4Address(group).is_multicast and port == "2222"
    assert endpoints["input_local_udp"] == "127.0.0.1:2222"
    print(f"OpENer selected multicast group {group}:{port}.")


def check_object_list(cli, adapter, root):
    root.mkdir()
    with run_adapter(adapter, root):
        result = subprocess.run([cli, "list-objects", ADAPTER, "127.0.0.1"],
                                capture_output=True, timeout=10, creationflags=subprocess.CREATE_NO_WINDOW)
    (root / "result.json").write_bytes(result.stdout)
    assert result.returncode == 1 and not result.stderr, (result.stdout, result.stderr)
    report = json.loads(result.stdout)
    assert (report["class"], report["instance"], report["class_ids"]) == (2, 1, None)
    reply, = report["results"]
    assert reply["status"] == "cip_rejected" and reply["general_status"] == 0x14
    print("OpENer reported the optional Message Router Object List as unsupported.")


def check_attribute_list(cli, adapter, root):
    root.mkdir()
    with run_adapter(adapter, root):
        result = subprocess.run(
            [cli, "read-attribute-list", ADAPTER, "127.0.0.1", "1", "1", "1:2", "4:2", "6:4"],
            capture_output=True, timeout=10, creationflags=subprocess.CREATE_NO_WINDOW,
        )
    (root / "result.json").write_bytes(result.stdout)
    assert result.returncode == 0 and not result.stderr, (result.stdout, result.stderr)
    report = json.loads(result.stdout)
    assert report["general_status"] == 0 and report["complete"]
    assert [(entry["attribute"], entry["status"], entry["data_hex"]) for entry in report["results"]] == [
        (1, 0, "01 00"), (4, 0, "02 03"), (6, 0, "15 CD 5B 07"),
    ]
    print("OpENer returned three fixed-width Identity Object attributes in one list reply.")


def check_instance_list(cli, adapter, root):
    root.mkdir()
    with run_adapter(adapter, root):
        result = subprocess.run([cli, "list-instances", ADAPTER, "127.0.0.1", "4"],
                                capture_output=True, timeout=10, creationflags=subprocess.CREATE_NO_WINDOW)
    (root / "result.json").write_bytes(result.stdout)
    assert result.returncode == 1 and not result.stderr, (result.stdout, result.stderr)
    report = json.loads(result.stdout)
    assert report["path"] == {"class": 4, "instance": 0, "attribute": None}
    assert report["general_status"] == 0x08 and report["instance_ids"] is None
    print("OpENer rejected the optional Find_Next_Object_Instance service for Assembly.")


def check_class_info(cli, adapter, root):
    root.mkdir()
    with run_adapter(adapter, root):
        result = subprocess.run([cli, "class-info", ADAPTER, "127.0.0.1", "0x04"],
                                capture_output=True, timeout=10, creationflags=subprocess.CREATE_NO_WINDOW)
    (root / "result.json").write_bytes(result.stdout)
    assert result.returncode == 0, (result.stdout, result.stderr)
    report = json.loads(result.stdout)
    assert report["class"] == 4
    replies = report["results"]
    assert [entry["path"]["attribute"] for entry in replies] == list(range(1, 8))
    assert all(entry["path"]["instance"] == 0 for entry in replies)
    assert int(replies[1]["decoded"]) >= int(replies[2]["decoded"]) > 0
    for field, entry in zip(("optional_instance_attributes", "optional_services"), replies[3:5]):
        if entry["status"] == "cip_rejected":
            assert entry["general_status"] in (0x08, 0x14)
            assert report[field] is None
        else:
            raw = bytes.fromhex(entry["data_hex"])
            count, = struct.unpack_from("<H", raw)
            assert report[field] == list(struct.unpack(f"<{count}H", raw[2:]))
    print("OpENer reported Assembly class metadata and separate optional lists or rejections.")


def check_tcpip_info(cli, adapter, root):
    root.mkdir()
    with run_adapter(adapter, root):
        result = subprocess.run([cli, "tcpip-info", ADAPTER, "127.0.0.1", "1"],
                                capture_output=True, timeout=10, creationflags=subprocess.CREATE_NO_WINDOW)
    (root / "result.json").write_bytes(result.stdout)
    assert result.returncode == 0, (result.stdout, result.stderr)
    report = json.loads(result.stdout)
    assert (report["class"], report["instance"]) == (0xF5, 1)
    replies = report["results"]
    assert [entry["path"]["attribute"] for entry in replies] == list(range(1, 7))
    assert all(entry["status"] == "success" and entry["decoded"] is not None for entry in replies)
    assert replies[3]["decoded"] == "20 F6 24 01"
    assert replies[4]["data_hex"].startswith("02 00 00 7F 00 00 00 FF ")
    assert replies[4]["decoded"].startswith("IP 127.0.0.2, Mask 255.0.0.0, ")
    print("OpENer TCP/IP Interface address bytes and Physical Link Object path passed.")


def check_tcpip_diagnostics(cli, adapter, root):
    root.mkdir()
    with run_adapter(adapter, root):
        result = subprocess.run(
            [cli, "tcpip-info", ADAPTER, "127.0.0.1", "1", "--diagnostics"],
            capture_output=True, timeout=10, creationflags=subprocess.CREATE_NO_WINDOW,
        )
    (root / "result.json").write_bytes(result.stdout)
    assert result.returncode == 0 and not result.stderr, (result.stdout, result.stderr)
    report = json.loads(result.stdout)
    assert report["network_diagnostics"] == {
        "multicast_pending": False, "multicast_ttl": 1,
        "multicast_configuration": {
            "allocation_control": 0, "reserved": 0, "address_count": 1, "start_address": "239.192.1.32",
        },
        "encapsulation_inactivity_timeout_seconds": 120,
    }
    print("OpENer returned TTL 1, multicast allocation starting at 239.192.1.32, and 120 s TCP inactivity.")


def check_acd_info(cli, adapter, root):
    root.mkdir()
    with run_adapter(adapter, root):
        result = subprocess.run([cli, "acd-info", ADAPTER, "127.0.0.1", "1"],
                                capture_output=True, timeout=10, creationflags=subprocess.CREATE_NO_WINDOW)
    (root / "result.json").write_bytes(result.stdout)
    assert result.returncode == 0 and not result.stderr, (result.stdout, result.stderr)
    report = json.loads(result.stdout)
    assert (report["class"], report["instance"]) == (0xF5, 1)
    assert report["address_conflict_detection"] == {
        "capable": False, "enabled": None, "conflict_detected": False, "fault": False, "last_conflict": None,
    }
    assert [row["path"]["attribute"] for row in report["results"]] == [1, 2, 10, 11]
    assert [row["general_status"] for row in report["results"][2:]] == [0x14, 0x14]
    print("OpENer returned IPv4 status and capability flags with unsupported ACD detail attributes.")


def check_link_info(cli, adapter, root):
    root.mkdir()
    with run_adapter(adapter, root):
        result = subprocess.run([cli, "link-info", ADAPTER, "127.0.0.1", "1"],
                                capture_output=True, timeout=10, creationflags=subprocess.CREATE_NO_WINDOW)
    (root / "result.json").write_bytes(result.stdout)
    assert result.returncode == 0, (result.stdout, result.stderr)
    report = json.loads(result.stdout)
    assert (report["class"], report["instance"]) == (0xF6, 1)
    replies = report["results"]
    assert [entry["path"]["attribute"] for entry in replies] == list(range(1, 6))
    assert [entry["decoded"] for entry in replies[:3]] == [
        "100 Mb/s", "0x0000000F [Link up, full duplex, negotiation status 3]", "02:00:00:00:00:02",
    ]
    assert all(entry["status"] == "cip_rejected" and entry["general_status"] == 0x14
               for entry in replies[3:])
    print("OpENer Ethernet Link speed, flags, MAC address and optional counter rejections passed.")


def check_link_port_details(cli, adapter, root):
    root.mkdir()
    with run_adapter(adapter, root):
        result = subprocess.run([cli, "link-info", ADAPTER, "127.0.0.1", "1", "--port-details"],
                                capture_output=True, timeout=10, creationflags=subprocess.CREATE_NO_WINDOW)
    (root / "result.json").write_bytes(result.stdout)
    assert result.returncode == 0 and not result.stderr, (result.stdout, result.stderr)
    report = json.loads(result.stdout)
    assert (report["class"], report["instance"]) == (0xF6, 1)
    assert [row["path"]["attribute"] for row in report["results"]] == list(range(1, 12))
    details = report["port_details"]
    assert details["interface_type"] == 2 and details["operational_state"] is None
    assert details["administrative_state"] is None
    assert details["capabilities"] == {
        "flags": 2, "manual_setting_requires_reset": False, "auto_negotiate": True,
        "auto_mdix": False, "manual_speed_duplex": False,
        "speed_duplex_options": [{"speed_mbps": 100, "duplex_code": 1}],
    }
    assert [row["general_status"] for row in report["results"][7:9]] == [0x14, 0x14]
    print("OpENer returned twisted-pair type and advertised 100 Mb/s full duplex.")


def check_lldp_neighbor(cli, adapter, root):
    root.mkdir()
    with run_adapter(adapter, root):
        result = subprocess.run([cli, "lldp-neighbor", ADAPTER, "127.0.0.1", "1"],
                                capture_output=True, timeout=10, creationflags=subprocess.CREATE_NO_WINDOW)
    (root / "result.json").write_bytes(result.stdout)
    assert result.returncode == 1 and not result.stderr, (result.stdout, result.stderr)
    report = json.loads(result.stdout)
    assert (report["class"], report["instance"]) == (0x10A, 1)
    assert [row["path"]["attribute"] for row in report["results"]] == list(range(1, 10))
    assert all(row["status"] == "cip_rejected" and row["general_status"] == 0x05 for row in report["results"])
    assert all(value is None for value in report["neighbor"].values())
    print("OpENer returned CIP status 0x05 for all LLDP Data Table attributes.")


def check_lldp_management_unavailable(cli, adapter, root):
    root.mkdir()
    with run_adapter(adapter, root):
        result = subprocess.run([cli, "lldp-info", ADAPTER, "127.0.0.1", "1"],
                                capture_output=True, timeout=10, creationflags=subprocess.CREATE_NO_WINDOW)
    (root / "result.json").write_bytes(result.stdout)
    assert result.returncode == 1 and not result.stderr, (result.stdout, result.stderr)
    report = json.loads(result.stdout)
    assert (report["class"], report["instance"]) == (0x109, 1)
    assert [row["path"]["attribute"] for row in report["results"]] == list(range(1, 6))
    assert all(row["status"] == "cip_rejected" and row["general_status"] == 0x05 for row in report["results"])
    assert all(value is None for value in report["lldp"].values())
    print("OpENer returned CIP status 0x05 for all LLDP Management attributes.")


def check_file_object(cli, adapter, eds, root):
    root.mkdir()
    reports = []
    output = root / "retrieved.eds"
    with run_adapter(adapter, root):
        for instance in ("0", "0xC8"):
            result = subprocess.run([cli, "file-info", ADAPTER, "127.0.0.1", instance],
                                    capture_output=True, timeout=10, creationflags=subprocess.CREATE_NO_WINDOW)
            (root / f"file-{instance}.json").write_bytes(result.stdout)
            assert result.returncode == 0 and not result.stderr, (result.stdout, result.stderr)
            reports.append(json.loads(result.stdout))
        result = subprocess.run([cli, "fetch-file", ADAPTER, "127.0.0.1", "0xC8", output],
                                capture_output=True, timeout=40, creationflags=subprocess.CREATE_NO_WINDOW)
        (root / "upload.json").write_bytes(result.stdout)
        assert result.returncode == 0 and not result.stderr, (result.stdout, result.stderr)
        upload = json.loads(result.stdout)["file"]
    directory, report = reports
    entry, = directory["directory"]
    assert (directory["class"], directory["instance"], entry["instance"]) == (0x37, 0, 200)
    assert entry["file_names"][0]["text"] == "EDS.txt"
    file = report["file"]
    assert file["file_names"] == entry["file_names"] and file["instance_names"] == entry["instance_names"]
    data = eds.read_bytes()
    assert file["size_bytes"] == len(data) and file["checksum_word"] == (-sum(data)) & 0xFFFF
    assert (file["state_code"], file["access_rule"], file["encoding_format"]) == (2, 1, 0)
    assert output.read_bytes() == data
    assert (upload["size_bytes"], upload["checksum_word"]) == (len(data), file["checksum_word"])
    assert upload["transfer_packets"] > 1 and upload["encoding_format"] == 0
    imported = call(cli, root, "retrieved-profiles", "eds", output)
    assert any(profile["id"] == "Connection2" for profile in imported["profiles"])
    print(f"OpENer uploaded and verified {len(data)} source EDS bytes in {upload['transfer_packets']} packets.")


def check_dlr_info(cli, adapter, root):
    root.mkdir()
    with run_adapter(adapter, root):
        for details in (False, True):
            command = [cli, "dlr-info", ADAPTER, "127.0.0.1", "1"]
            if details:
                command.append("--supervisor-details")
            result = subprocess.run(command, capture_output=True, timeout=10,
                                    creationflags=subprocess.CREATE_NO_WINDOW)
            (root / ("supervisor.json" if details else "result.json")).write_bytes(result.stdout)
            assert result.returncode == 0 and not result.stderr, (result.stdout, result.stderr)
            report = json.loads(result.stdout)
            assert (report["class"], report["instance"]) == (0x47, 1)
            dlr = report["dlr"]
            assert dlr["topology_code"] == 0 and dlr["network_status_code"] == 0
            assert dlr["active_supervisor"] == {"ipv4": None, "mac_address": None}
            assert dlr["capability_flags"] == 0x82
            attrs = [1, 2, 10, 12] + ([3, 5, 6, 7, 8, 11] if details else [])
            rows = report["results"]
            assert [row["path"]["attribute"] for row in rows] == attrs
            assert [row["decoded"] for row in rows[:3]] == [
                "Linear (0)", "Normal (0)", "No address reported",
            ]
            assert all(row["status"] == "cip_rejected" and row["general_status"] == 0x14
                       for row in rows[4:])
    print("DLR-enabled OpENer reported linear topology, normal status, and unsupported supervisor details.")


def check_dlr_participants_unavailable(cli, adapter, root):
    root.mkdir()
    with run_adapter(adapter, root):
        for paged in (False, True):
            command = [cli, "dlr-participants", ADAPTER, "127.0.0.1", "1"]
            if paged:
                command.append("--paged")
            result = subprocess.run(command, capture_output=True, timeout=10,
                                    creationflags=subprocess.CREATE_NO_WINDOW)
            (root / ("paged.json" if paged else "result.json")).write_bytes(result.stdout)
            assert result.returncode == 1 and not result.stderr, (result.stdout, result.stderr)
            report = json.loads(result.stdout)
            assert (report["class"], report["instance"]) == (0x47, 1)
            attrs = [8, 8] if paged else [8, 9, 8]
            assert [row["path"]["attribute"] for row in report["results"]] == attrs
            assert all(row["status"] == "cip_rejected" and row["general_status"] == 0x14
                       for row in report["results"])
            participant_list = report["participant_list"]
            if paged:
                assert report["pages"] == [] and report["list_service"] == "Get_Member"
                assert participant_list.pop("list_issue") == "The initial participant count was unavailable."
            assert participant_list == {
                "count_before": None, "count_after": None, "returned_count": None,
                "count_status": "unavailable", "entries": None,
            }
    print("DLR-enabled OpENer rejected the participant attributes. Paged reads stopped before requesting members.")


def check_time_sync_unavailable(cli, adapter, root):
    root.mkdir()
    with run_adapter(adapter, root):
        result = subprocess.run([cli, "time-sync-info", ADAPTER, "127.0.0.1", "1"],
                                capture_output=True, timeout=10, creationflags=subprocess.CREATE_NO_WINDOW)
    (root / "result.json").write_bytes(result.stdout)
    assert result.returncode == 1 and not result.stderr, (result.stdout, result.stderr)
    report = json.loads(result.stdout)
    assert (report["class"], report["instance"]) == (0x43, 1)
    assert [row["path"]["attribute"] for row in report["results"]] == [1, 2, 8, 18, 5, 6, 7, 12, 27]
    assert all(row["status"] == "cip_rejected" and row["general_status"] == 0x05 for row in report["results"])
    assert all(value is None for value in report["time_sync"].values())
    print("OpENer returned CIP status 0x05 for all Time Sync attributes.")


def check_manager_info(cli, adapter, root):
    root.mkdir()
    with run_adapter(adapter, root):
        result = subprocess.run([cli, "manager-info", ADAPTER, "127.0.0.1", "1"],
                                capture_output=True, timeout=10, creationflags=subprocess.CREATE_NO_WINDOW)
    (root / "result.json").write_bytes(result.stdout)
    assert result.returncode == 1 and not result.stderr, (result.stdout, result.stderr)
    report = json.loads(result.stdout)
    assert (report["class"], report["instance"]) == (6, 1)
    replies = report["results"]
    assert [entry["path"]["attribute"] for entry in replies] == list(range(1, 9))
    assert all(entry["status"] == "cip_rejected" and entry["general_status"] == 0x14
               for entry in replies)
    print("OpENer reported all eight Connection Manager counters as unsupported.")


def check_qos_info(cli, adapter, root):
    root.mkdir()
    with run_adapter(adapter, root):
        result = subprocess.run([cli, "qos-info", ADAPTER, "127.0.0.1", "1"],
                                capture_output=True, timeout=10, creationflags=subprocess.CREATE_NO_WINDOW)
    (root / "result.json").write_bytes(result.stdout)
    assert result.returncode == 0 and not result.stderr, (result.stdout, result.stderr)
    report = json.loads(result.stdout)
    assert (report["class"], report["instance"]) == (0x48, 1)
    replies = report["results"]
    assert [entry["path"]["attribute"] for entry in replies] == list(range(1, 9))
    assert all(entry["status"] == "cip_rejected" and entry["general_status"] == 0x14 for entry in replies[:3])
    assert [entry["decoded"] for entry in replies[3:]] == ["55", "47", "43", "31", "27"]
    print("OpENer returned the configured DSCP settings and rejected its three unsupported attributes.")


def check_assembly_info(cli, adapter, root):
    root.mkdir()
    with run_adapter(adapter, root):
        for instance, size in ((100, 32), (151, 10)):
            result = subprocess.run([cli, "assembly-info", ADAPTER, "127.0.0.1", str(instance)],
                                    capture_output=True, timeout=10, creationflags=subprocess.CREATE_NO_WINDOW)
            (root / f"instance-{instance}.json").write_bytes(result.stdout)
            assert result.returncode == 0 and not result.stderr, (result.stdout, result.stderr)
            report = json.loads(result.stdout)
            assert (report["class"], report["instance"]) == (4, instance)
            assert (report["declared_size_bytes"], report["data_size_bytes"], report["sizes_match"]) == (
                size, size, True,
            )
            declared, data = report["results"]
            assert declared["data_hex"] == f"{size:02X} 00" and declared["decoded"] == f"{size} bytes"
            assert data["decoded"] is None and len(bytes.fromhex(data["data_hex"])) == size
    print("OpENer reported and returned 32 input assembly bytes and 10 configuration assembly bytes.")


def check_profile_assemblies(cli, adapter, root):
    root.mkdir()
    source = PROFILE.read_text(encoding="utf-8")
    owner = root / "owner.toml"
    owner.write_text(
        source.replace("input_only = true", "input_only = false")
        .replace("output_instance = 152", "output_instance = 150")
        .replace("output_size = 0", "output_size = 32")
        .replace("config_size = 0", "config_size = 10")
        .replace('output_hex = ""', f'output_hex = "{bytes(32).hex(" ")}"')
        .replace('config_hex = ""', f'config_hex = "{bytes(10).hex(" ")}"'),
        encoding="utf-8",
    )
    with run_adapter(adapter, root):
        for name, profile, expected in (
            ("input-only", PROFILE, [(100, 32), (152, 0)]),
            ("owner", owner, [(100, 32), (150, 32), (151, 10)]),
        ):
            result = subprocess.run([cli, "check-assemblies", profile], capture_output=True,
                                    timeout=10, creationflags=subprocess.CREATE_NO_WINDOW)
            (root / f"{name}.json").write_bytes(result.stdout)
            assert result.returncode == 0 and not result.stderr, (result.stdout, result.stderr)
            report = json.loads(result.stdout)
            assert report["matches_profile"] is True
            assert [(check["instance"], check["declared_size_bytes"]) for check in report["checks"]] == expected
    print("OpENer verified the input-only heartbeat and the owner profile's input, output, and configuration sizes.")


def check_explicit_write(cli, adapter, root, identity, *, connected=False):
    root.mkdir()
    pin = ":".join(str(identity[field]) for field in ("vendor", "device_type", "code", "serial"))
    address = [ADAPTER, "127.0.0.1", "4", "154", "3"]
    # Assembly 154 is the sample application's dedicated explicit data buffer.
    text = "Bench \u00e9"
    value = text.encode("utf-8").ljust(32, b"\0").hex(" ").upper()
    with run_adapter(adapter, root):
        for name, args in (
            ("before", ["read", *address]),
            ("write", ["write-attribute", *address, text, "--type", "Utf8", "--text-bytes", "32",
                       "--apply", pin, "--readback"]),
            ("after", ["read", *address]),
        ):
            if name == "write":
                before = json.loads((root / "before.json").read_text(encoding="utf-8"))
                args.extend(("--expect-current", before["data_hex"]))
                if connected:
                    args.append("--connected")
            result = subprocess.run([cli, *args], capture_output=True, timeout=10,
                                    creationflags=subprocess.CREATE_NO_WINDOW)
            (root / f"{name}.json").write_bytes(result.stdout)
            assert result.returncode == 0, (name, result.stdout, result.stderr)
    before = json.loads((root / "before.json").read_text(encoding="utf-8"))
    write = json.loads((root / "write.json").read_text(encoding="utf-8"))
    after = json.loads((root / "after.json").read_text(encoding="utf-8"))
    assert write["result"]["outcome"] == "acknowledged"
    assert write["typed_value"] == text and write["encoding"]["string_length"] == 32
    assert write["result"]["current_value"] == {
        "outcome": "matched", "expected_hex": before["data_hex"], "data_hex": before["data_hex"],
    }
    assert write["result"]["readback"] == {"outcome": "matched", "data_hex": value}
    assert write["result"]["observed_identity"]["serial"] == identity["serial"]
    assert after["data_hex"] == write["value_hex"] == value and before["data_hex"] != value
    if connected:
        assert write["class3_size"] == 504 and write["result"]["forward_close"] == {"outcome": "confirmed"}
    mode = "Class 3" if connected else "unconnected CIP"
    print(f"OpENer acknowledged the guarded UTF-8 write over {mode} and matched all 32 bytes on readback.")


def check_connected_reads(cli, adapter, root, identity):
    root.mkdir()
    source = PROFILE.read_text(encoding="utf-8")
    for name, rejected, size in (("success", False, 504), ("mixed", True, 504), ("large", False, 4002)):
        case = root / name
        case.mkdir()
        profile = case / "profile.toml"
        requests = [("Product name", 7)]
        if rejected:
            requests.append(("Unsupported attribute", 127))
        requests.append(("Serial number", 6))
        size_override = f"\ncip_class3_size = {size}\n" if size != 504 else ""
        profile.write_text(source + size_override + "".join(
            f'\n[[app.cip_reads]]\nname = "{label}"\npath = {{ class = 1, instance = 1, attribute = {attribute} }}\n'
            for label, attribute in requests
        ), encoding="utf-8")
        with run_adapter(adapter, case) as log:
            result = subprocess.run([cli, "read-saved-all", profile, "--connected"],
                                    capture_output=True, timeout=10, creationflags=subprocess.CREATE_NO_WINDOW)
        (case / "result.json").write_bytes(result.stdout)
        assert result.returncode == int(rejected), (result.stdout, result.stderr)
        report = json.loads(result.stdout)
        replies = report["results"]
        assert report["class3_size"] == size and report["large_forward_open"] == (size > 511)
        assert report["forward_close"] == {"outcome": "confirmed"}
        assert [reply["name"] for reply in replies] == [item[0] for item in requests]
        assert replies[0]["decoded"] == identity["name"]
        assert replies[-1]["decoded"] == f"0x{identity['serial']:08X}"
        assert all(reply["status"] == "success" for reply in (replies[0], replies[-1]))
        if rejected:
            assert replies[1]["status"] == "cip_rejected" and replies[1]["general_status"] == 0x14
        trace = log.read_text(encoding="utf-8", errors="replace")
        if size > 511:
            assert "notify: calling LargeForwardOpen service" in trace
        assert trace.count("Class 3 sequence number:") == len(requests)
        assert "ForwardClose: ConnSerNo" in trace
    print("OpENer Class 3 standard and large opens, direct reads, partial rejection and Forward_Close passed.")
    case = root / "packet-unsupported"
    case.mkdir()
    with run_adapter(adapter, case) as log:
        result = subprocess.run(
            [cli, "read-saved-all", root / "success/profile.toml", "--connected", "--multiple-service-packet"],
            capture_output=True, timeout=10, creationflags=subprocess.CREATE_NO_WINDOW,
        )
    (case / "result.json").write_bytes(result.stdout)
    assert result.returncode == 1, (result.stdout, result.stderr)
    report = json.loads(result.stdout)
    assert report["packet_error"] == {"general_status": 0x08, "extended_status": []}
    assert report["results"] == [] and report["forward_close"] == {"outcome": "confirmed"}
    trace = log.read_text(encoding="utf-8", errors="replace")
    assert trace.count("Class 3 sequence number:") == 1 and "ForwardClose: ConnSerNo" in trace
    print("OpENer rejected the Class 3 Multiple Service Packet with status 0x08 and confirmed close.")


@contextmanager
def controlling_heartbeat(route=b""):
    """Independent loopback originator. Its input stream is observed by the listener."""
    local, config, out, inp = "127.0.0.1", 151, 152, 100
    serial, vendor, originator = 0x45CE, 0, 0x6D6B7212
    path = route + bytes((0x20, 4, 0x24, config, 0x2C, out, 0x2C, inp))
    timeout = b"\x0a\x0a"
    header = struct.Struct("<HHII8sI")
    with socket.socket() as tcp, socket.socket(type=socket.SOCK_DGRAM) as udp:
        tcp.bind((local, 0))
        tcp.settimeout(2)
        tcp.connect((ADAPTER, 44818))
        udp.bind((local, 0))
        handle, sequence = 0, 0

        def exchange(command, payload):
            nonlocal sequence
            sequence += 1
            context = sequence.to_bytes(8, "little")
            tcp.sendall(header.pack(command, len(payload), handle, 0, context, 0) + payload)
            cmd, size, session, status, ctx, options = header.unpack(recv_exact(tcp, header.size))
            assert cmd == command and ctx == context and status == options == 0
            assert not handle or session == handle
            return session, recv_exact(tcp, size)

        def cip(service, payload, *items):
            request = bytes((service, 2, 0x20, 6, 0x24, 1)) + payload
            _, response = exchange(0x6F, rr_reply(request, *items))
            parsed = rr_items(response)
            assert parsed[0xB2][:4] == bytes((service | 0x80, 0, 0, 0)), parsed
            return parsed

        register = b"\x01\x00\x00\x00"
        handle, data = exchange(0x65, register)
        assert handle and data == register
        body = timeout + struct.pack("<IIHHIB3xIHIHBB", 0, 0x7AB89F01, serial, vendor,
                                     originator, 3, 30000, 0x4802, 30000, 0x2822, 1, len(path) // 2)
        opened = cip(0x54, body + path, (0x8001, sockaddr("0.0.0.0", 2222)))
        ot, to, cs, v, osn, ot_api, to_api = struct.unpack_from("<IIHHIII", opened[0xB2], 4)
        _, output_port = struct.unpack_from(">HH", opened[0x8000])
        _, group_port, group_addr = struct.unpack(">HH4s8x", opened[0x8001])
        assert (cs, v, osn, ot_api, to_api) == (serial, vendor, originator, 30000, 30000)
        stop = threading.Event()
        errors = []

        def send():
            try:
                seq = 1
                while not stop.is_set():
                    udp.sendto(io_packet(ot, seq, b""), (ADAPTER, output_port))
                    seq += 1
                    stop.wait(0.030)
            except OSError as error:
                errors.append(error)

        worker = threading.Thread(target=send, daemon=True)
        worker.start()
        try:
            yield {
                "ot": ot, "to": to, "group": f"{socket.inet_ntoa(group_addr)}:{group_port}",
                "triad": {"connection_serial": serial, "originator_vendor": vendor, "originator_serial": originator},
            }
        finally:
            stop.set()
            worker.join(timeout=2)
            assert not worker.is_alive() and not errors, errors
            close = timeout + struct.pack("<HHIBB", serial, vendor, originator, len(path) // 2, 0)
            closed = cip(0x4E, close + path)
            assert closed[0xB2][4:12] == close[2:10]
            tcp.sendall(header.pack(0x66, 0, handle, 0, bytes(8), 0))


def check_listen_only(cli, adapter, root, eds, identity, seconds):
    root.mkdir()
    source = "input_multicast = true\n" + PROFILE.read_text(encoding="utf-8")
    listener_profile = root / "listener.toml"
    listener_profile.write_text(
        "listen_only = true\n" + source.replace("output_instance = 152", "output_instance = 153")
        .replace("[app]\n", "[app]\nauto_reconnect = true\n"),
        encoding="utf-8",
    )
    validated = call(cli, root, "listener-preflight", "validate", listener_profile, eds, "Connection3")
    assert validated["connection_valid"] and validated["listen_only"] and validated["input_multicast"]
    assert not validated["requests_output_ownership"] and not validated["asserts_run"]
    assert validated["configuration_bytes"] == 0 and validated["output"]["payload_bytes"] == 0
    assert {row["field"]: row["state"] for row in validated["origins"]}["Ownership"] == "eds"

    expected = ":".join(str(identity[field]) for field in ("vendor", "device_type", "code", "serial"))
    for suffix, old, new in (
        ("unicast", "input_multicast = true", "input_multicast = false"),
        ("owner", "input_only = true", "input_only = false"),
        ("run-header", "output_run_idle = false", "output_run_idle = true"),
        ("output-bytes", 'output_size = 0\nconfig_instance', 'output_size = 2\nconfig_instance'),
        ("config-bytes", 'config_size = 0\nconfig_hex = ""', 'config_size = 2\nconfig_hex = "AA BB"'),
    ):
        path = root / f"invalid-{suffix}.toml"
        original = listener_profile.read_text(encoding="utf-8")
        assert old in original
        path.write_text(original.replace(old, new), encoding="utf-8")
        invalid = subprocess.run([cli, "capture", path, root / suffix, "1", expected],
                                 capture_output=True, timeout=5, creationflags=subprocess.CREATE_NO_WINDOW)
        assert invalid.returncode == 1 and b"Listen-only requires" in invalid.stderr, invalid.stderr
        assert not (root / suffix).exists()

    qualify = subprocess.run(
        [cli, "qualify", listener_profile, root / "qualification", "loopback", expected, "1"],
        capture_output=True, timeout=5, creationflags=subprocess.CREATE_NO_WINDOW,
    )
    assert qualify.returncode == 1 and b"use capture for listen-only" in qualify.stderr
    assert not (root / "qualification").exists()

    with run_adapter(adapter, root):
        orphan = subprocess.run([cli, "capture", listener_profile, root / "no-controller", "1", expected],
                                capture_output=True, timeout=10, creationflags=subprocess.CREATE_NO_WINDOW)
        (root / "no-controller.toml").write_bytes(orphan.stdout)
        rejected = tomllib.loads(orphan.stdout.decode("utf-8"))
        assert orphan.returncode == 1 and rejected["listen_only"]
        assert "0x0119" in rejected["cip_error"] and "no controlling connection" in rejected["cip_error"]
        assert rejected["sent"] == rejected["written"] == 0
        assert all(key not in rejected for key in ("attempts", "cyclic_io", "forward_close"))

        with controlling_heartbeat() as producer:
            # A second listener must still see this producer after the first closes.
            for name in ("listener", "next-listener"):
                listener = call(cli, root, f"{name}-result", "capture", listener_profile,
                                root / name, str(seconds), expected, timeout=seconds + 10)
                check_capture(listener, seconds)
                assert listener["listen_only"] and "attempts" not in listener
                assert listener["sent"] > 0
                endpoints = listener["cyclic_io"]
                assert endpoints["input_multicast_destination"] == producer["group"]
                assert endpoints["to_connection_id"] == producer["to"]
                assert endpoints["ot_connection_id"] != producer["ot"]
                assert endpoints["input_local_udp"] == "127.0.0.1:2222"
    print("OpENer rejected the orphan listener, then shared the producer's group and T->O ID. "
          "A second listener read the same producer after the first closed.")


def check_connection_data(cli, adapter, root):
    root.mkdir()
    command = [cli, "connection-data", ADAPTER, "127.0.0.1"]
    with run_adapter(adapter, root):
        with controlling_heartbeat() as connection:
            triad = connection["triad"]
            selector = ":".join(str(triad[field]) for field in (
                "connection_serial", "originator_vendor", "originator_serial",
            ))
            search = subprocess.run([*command, selector], capture_output=True, timeout=10,
                                    creationflags=subprocess.CREATE_NO_WINDOW)
            (root / "search.json").write_bytes(search.stdout)
            assert search.returncode == 0 and not search.stderr, (search.stdout, search.stderr)
            record = json.loads(search.stdout)["decoded"]
            assert record["triad"] == triad
            for key, expected_id in (("o_to_t", connection["ot"]), ("t_to_o", connection["to"])):
                assert record[key]["originator_connection_id"] == record[key]["target_connection_id"] == expected_id
                assert record[key]["reported_rpi_us"] == 30000
                assert record[key]["timeout_multiplier_code"] == 3
            lookup = subprocess.run([*command, str(record["number"])], capture_output=True, timeout=10,
                                    creationflags=subprocess.CREATE_NO_WINDOW)
            (root / "lookup.json").write_bytes(lookup.stdout)
            assert lookup.returncode == 0 and not lookup.stderr, (lookup.stdout, lookup.stderr)
            by_number = json.loads(lookup.stdout)["decoded"]
            assert (by_number["number"], by_number["triad"]) == (record["number"], triad)
        missing = subprocess.run([*command, selector], capture_output=True, timeout=10,
                                 creationflags=subprocess.CREATE_NO_WINDOW)
        (root / "after-close.json").write_bytes(missing.stdout)
        assert missing.returncode == 1 and json.loads(missing.stdout)["general_status"] == 0x05
    print("OpENer found an active input-only connection by triad and number, then rejected the closed connection.")


def check_owner(adapter, test_exe, root):
    root.mkdir()
    with run_adapter(adapter, root) as adapter_log:
        result = subprocess.run(
            [test_exe, "opener_mirrors_two_staged_owner_outputs", "--ignored", "--nocapture"],
            capture_output=True, creationflags=subprocess.CREATE_NO_WINDOW, timeout=15,
        )
        (root / "test.log").write_bytes(result.stdout + result.stderr)
        if result.returncode != 0 or b"1 passed" not in result.stdout:
            raise RuntimeError(f"OpENer cyclic owner test failed. See {root}")
    assert "ForwardClose: ConnSerNo" in adapter_log.read_text(encoding="utf-8", errors="replace")
    print("OpENer confirmed cyclic Exclusive Owner and mirrored both 32-byte output buffers.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path, help="Path to eipmaster-cli.exe")
    parser.add_argument("checkout", type=Path, help="OpENer Git checkout containing the pinned commit")
    parser.add_argument("directory", type=Path, help="New directory for the adapter build and capture")
    parser.add_argument("--seconds", type=int, default=60)
    parser.add_argument("--explore", action="store_true", help="Also test discovery, explicit reads and keyed Large Forward_Open")
    parser.add_argument("--dlr", action="store_true", help="Initialize OpENer's basic DLR object and check its diagnostics")
    parser.add_argument("--file-object", type=Path, help="OpENerFileObject checkout containing the pinned extension commit")
    parser.add_argument("--multicast", action="store_true", help="Also capture OpENer multicast T->O")
    parser.add_argument("--default-unicast", action="store_true", help="Also capture with the implicit UDP 2222 input port")
    parser.add_argument("--listen-only", action="store_true", help="Also attach a listener to a controlling multicast session")
    parser.add_argument("--owner-test", type=Path, help="Also run the compiled assembly-scanner Rust test executable against OpENer")
    args = parser.parse_args()
    if sys.platform != "win32" or not 2 <= args.seconds <= 300:
        parser.error("This fixture requires Windows and a duration from 2 to 300 seconds")
    root = args.directory.resolve()
    root.mkdir(parents=True)
    cli = args.exe.resolve()
    file_object = args.file_object.resolve() if args.file_object else None
    adapter, eds = build_adapter(args.checkout.resolve(), root, shared_io_fixture=args.listen_only, dlr=args.dlr,
                                 file_object=file_object)
    imported = call(cli, root, "eds", "eds", eds)
    profile = next(p for p in imported["profiles"] if p["id"] == "Connection2")
    assert profile["supported"] and profile["fields"]["Ownership"] == "Input-only"
    checked = call(cli, root, "preflight", "validate", PROFILE, eds, "Connection2")
    assert checked["connection_valid"] and checked["capture_config_valid"]
    assert not checked["requests_output_ownership"] and checked["configuration_bytes"] == 0
    origins = {item["field"]: item["state"] for item in checked["origins"]}
    assert origins.pop("Timeout multiplier code") == "manual"
    assert set(origins.values()) == {"eds"}
    with run_adapter(adapter, root) as log:
        identity = call(cli, root, "identity", "identity", ADAPTER, "127.0.0.1")["identity"]
        assert (identity["vendor"], identity["device_type"], identity["code"], identity["serial"]) == (
            1, 12, 65001, 123456789,
        )
        report = call(cli, root, "result", "capture", PROFILE, root / "capture", str(args.seconds),
                      "1:12:65001", timeout=args.seconds + 15)
    assert report["identity"] == identity
    assert "ForwardClose: ConnSerNo" in log.read_text(encoding="utf-8", errors="replace")
    check_capture(report, args.seconds)
    if file_object is not None:
        check_file_object(cli, adapter, eds, root / "file-object")
    if args.dlr:
        check_dlr_info(cli, adapter, root / "dlr-info")
        check_dlr_participants_unavailable(cli, adapter, root / "dlr-participants")
    if args.explore:
        check_identity_discovery_tcp(cli, adapter, root / "list-identity-tcp")
        check_list_services(cli, adapter, root / "list-services")
        check_explore(cli, adapter, root / "extended", identity, args.seconds)
        check_class_info(cli, adapter, root / "class-info")
        check_attribute_list(cli, adapter, root / "attribute-list")
        check_object_list(cli, adapter, root / "object-list")
        check_instance_list(cli, adapter, root / "instance-list")
        check_tcpip_info(cli, adapter, root / "tcpip-info")
        check_tcpip_diagnostics(cli, adapter, root / "tcpip-diagnostics")
        check_acd_info(cli, adapter, root / "acd-info")
        check_link_info(cli, adapter, root / "link-info")
        check_link_port_details(cli, adapter, root / "link-port-details")
        check_lldp_neighbor(cli, adapter, root / "lldp-neighbor")
        check_lldp_management_unavailable(cli, adapter, root / "lldp-management")
        check_time_sync_unavailable(cli, adapter, root / "time-sync")
        check_manager_info(cli, adapter, root / "manager-info")
        check_connection_data(cli, adapter, root / "connection-data")
        check_qos_info(cli, adapter, root / "qos-info")
        check_assembly_info(cli, adapter, root / "assembly-info")
        check_profile_assemblies(cli, adapter, root / "check-assemblies")
        check_explicit_write(cli, adapter, root / "explicit-write", identity)
        check_explicit_write(cli, adapter, root / "class3-write", identity, connected=True)
        check_connected_reads(cli, adapter, root / "connected-reads", identity)
    if args.multicast:
        check_multicast(cli, adapter, root / "multicast", identity, args.seconds)
    if args.default_unicast:
        check_default_unicast(cli, adapter, root / "default-unicast", identity, args.seconds)
    if args.listen_only:
        check_listen_only(cli, adapter, root / "listen-only", eds, identity, args.seconds)
    if args.owner_test:
        check_owner(adapter, args.owner_test.resolve(), root / "cyclic-owner")


if __name__ == "__main__":
    main()
