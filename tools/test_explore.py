"""Check discovery, explicit reads, and direct and routed Class 1 I/O on loopback."""

import argparse
import csv
import json
from pathlib import Path
import socket
import struct
import subprocess
import tomllib

from loopback_adapter import file_upload_payload, gzip_member, sockaddr
from test_cli import NO_WINDOW, PROFILE, with_adapter

LOCAL = "127.0.0.1"
EXTENDED_PORT_ROUTE = "1/2/300/192.0.2.100/4660/hex:0080FE/15/7"
EXTENDED_PORT_PATH = "01021f0b2c013139322e302e322e313030001f0334120080fe000f0f0007"
MAX_WORD_ROUTE = "1/hex:" + "ab" * 255 + "/1/hex:" + "cd" * 250


def check_routed_input(exe, root, source):
    bridge = "127.0.0.2"
    bridge_args = ("--address", bridge)
    serial = 0x12345679
    standard = root / "routed-input.toml"
    large = root / "routed-large-input.toml"
    setup = source.replace('device_ip = "127.0.0.1"', f'device_ip = "{bridge}"').replace("= 1000", "= 8000")
    standard.write_text('io_route = "1/3"\n' + setup, encoding="utf-8")
    multi_hop = "1/2/2/127.0.0.3/1/0"
    large.write_text(f'io_route = "{multi_hop}"\nlarge_forward_open = true\n'
                     + setup.replace("input_size = 4", "input_size = 600").replace("offset = 0", "offset = 596")
                     + "\n[electronic_key]\nvendor = 1\ndevice_type = 12\nproduct = 1\nmajor = 1\nminor = 0\n",
                     encoding="utf-8")
    extended_profile = root / "routed-large-extended-port.toml"
    extended_profile.write_text(large.read_text(encoding="utf-8").replace(multi_hop, EXTENDED_PORT_ROUTE),
                                encoding="utf-8")
    identity, peer = with_adapter(root, "routed-identity", [exe, "identity", bridge, LOCAL, "--route", "1/3"],
                                  "routed-io", fixture_args=bridge_args)
    identity = tomllib.loads(identity.stdout)
    assert identity["io_route"] == "1/3" and identity["identity"]["serial"] == serial
    assert identity["identity"]["name"] == "Loopback Routed Target"
    assert peer["routed_identity_attributes"] == ["all"] and "open_path_hex" not in peer

    common_path = "200424012cfe2c65"
    for mode, profile, route, expected_path, vendor in (
        ("routed-io", standard, "1/3", "0103" + common_path, 0),
        ("routed-io-large", large, multi_hop, (b"\x01\x02\x12\x09127.0.0.3\x00\x01\x00".hex()
                                               + "340401000c0001000100" + common_path), 1),
        ("routed-io-large-extended-port", extended_profile, EXTENDED_PORT_ROUTE,
         EXTENDED_PORT_PATH + "340401000c0001000100" + common_path, 1),
    ):
        output = root / mode
        result, peer = with_adapter(root, mode, [exe, "capture", profile, output, "1", f"{vendor}:12:1:{serial}"],
                                    mode, fixture_args=bridge_args)
        assert result.returncode == 0, (result.stdout, result.stderr)
        capture = tomllib.loads(result.stdout)
        assert capture["io_route"] == route and capture["identity"]["serial"] == serial
        assert capture["duration_reached"] and capture["forward_close"] == {"outcome": "confirmed"}
        assert capture["actual_ot_us"] == capture["actual_to_us"] == 8000
        assert capture["forward_open_triad"] == peer["open_request_triad"]
        assert capture["sequence_gaps"] == capture["buffer_overruns"] == peer["ot_invalid"] == 0
        assert capture["cyclic_io"]["output_destination"].startswith(bridge + ":")
        assert capture["cyclic_io"]["first_input_source"].startswith(bridge + ":")
        assert peer["open_path_hex"] == peer["close_path_hex"] == expected_path
        csv_path, = output.glob("*.csv")
        with csv_path.open(newline="", encoding="utf-8") as stream:
            values = [int(row["value"]) for row in csv.DictReader(stream)]
        assert len(values) == capture["written"] > 0
        if vendor == 1:
            assert set(values) == {0xA1B2C3D4}
        else:
            assert values[0] == peer["value_base"] and values[-1] > values[0]
        print(f"{mode}: {len(values)} samples at 8 ms, matching open and close paths, no sequence gaps")

    for case, mode, expected, message in (
        ("routed-replacement", "routed-io", f"0:12:1:{serial + 1}", "Identity mismatch"),
        ("routed-no-target", "routed-io-rejected-route", f"0:12:1:{serial}", "CIP router rejected"),
        ("routed-unexpected-peer", "routed-io-unexpected-peer", f"0:12:1:{serial}", "configured cyclic peer"),
    ):
        failed, peer = with_adapter(root, case, [exe, "capture", standard, root / case, "1", expected],
                                    mode, fixture_args=bridge_args)
        assert failed.returncode == 1
        report = tomllib.loads(failed.stdout)
        assert report["sent"] == report["written"] == 0 and "cyclic_io" not in report
        if mode == "routed-io-unexpected-peer":
            assert report["forward_close"] == {"outcome": "confirmed"}
            assert message in report["network_error"] and peer["forward_close"]
        else:
            assert message in report["identity_error"]
            assert "open_path_hex" not in peer and not peer["forward_close"]

    for name, invalid in (
        ("oversize-class1-path", standard.read_text(encoding="utf-8").replace("1/3", MAX_WORD_ROUTE)),
        ("invalid-route", standard.read_text(encoding="utf-8").replace("1/3", "1/")),
        ("routed-multicast-owner-listen-only", "listen_only = true\ninput_multicast = true\n"
         + standard.read_text(encoding="utf-8").replace("input_only = true", "input_only = false")),
        ("routed-unicast-listener", "listen_only = true\n" + standard.read_text(encoding="utf-8")),
        ("routed-input-run-idle", standard.read_text(encoding="utf-8").replace(
            "output_run_idle = false", "output_run_idle = true")),
    ):
        profile = root / f"{name}.toml"
        profile.write_text(invalid, encoding="utf-8")
        result = subprocess.run([exe, "validate", profile], capture_output=True, text=True, timeout=4,
                                creationflags=NO_WINDOW)
        checked = tomllib.loads(result.stdout)
        assert result.returncode == 1 and not checked["connection_valid"]
        if name == "oversize-class1-path":
            assert "Encoded connection path exceeds 255 words" in checked["connection_errors"]


def discover(exe):
    # The fixture sends independently encoded ListIdentity items and bad datagrams.
    with socket.socket(type=socket.SOCK_DGRAM) as server:
        server.bind((LOCAL, 44818))
        server.settimeout(4)
        with subprocess.Popen([exe, "discover", LOCAL, LOCAL], stdout=subprocess.PIPE,
                              stderr=subprocess.PIPE, text=True, creationflags=NO_WINDOW) as client:
            try:
                request, address = server.recvfrom(128)
                command, length, session, status, context, options = struct.unpack("<HHII8sI", request)
                assert address[0] == LOCAL and command == 0x63 and length == session == status == options == 0
                name = b"Loopback Adapter"
                item = struct.pack("<H", 1) + sockaddr(LOCAL, 44818)
                item += struct.pack("<HHHBBHIB", 0, 12, 1, 1, 0, 0x60, 0x12345678, len(name))
                item += name + b"\x03"
                payload = struct.pack("<HHH", 1, 0x0C, len(item)) + item
                def frame(ctx):
                    return struct.pack("<HHII8sI", 0x63, len(payload), 0, 0, ctx, 0) + payload
                valid = frame(context)
                server.sendto(valid[:-1], address)
                server.sendto(frame(bytes([context[0] ^ 1]) + context[1:]), address)
                server.sendto(valid, address)
                server.sendto(valid, address)
                stdout, stderr = client.communicate(timeout=5)
                assert client.returncode == 0, stderr
            finally:
                if client.poll() is None:
                    client.kill()
                    client.wait()
    report = json.loads(stdout)
    assert report["transport"] == "udp" and report["invalid_replies"] == 2 and not report["limit_reached"]
    device, = report["devices"]
    assert device["source"] == device["advertised_endpoint"] == f"{LOCAL}:44818"
    assert device["identity"]["serial"] == 0x12345678 and device["identity"]["name"] == name.decode()
    assert device["state"] == 3 and device["protocol_version"] == 1
    return report


def check_identity_discovery_tcp(exe, root):
    adapter = "127.0.0.2"
    for mode, error in (
        ("list-identity-stream", None),
        ("list-identity-stream-context", "ListIdentity reply sender context does not match"),
        ("list-identity-stream-rejected", "EIP encapsulation status 0x00000001"),
        ("list-identity-stream-malformed", "Invalid ListIdentity item list"),
    ):
        result, peer = with_adapter(
            root, mode, [exe, "discover", LOCAL, adapter, "--tcp"],
            mode, fixture_args=("--address", adapter),
        )
        request = bytes.fromhex(peer["request_hex"])
        assert len(request) == 24 and request[:12] == bytes.fromhex("63 00 00 00 00 00 00 00 00 00 00 00")
        assert request[20:] == bytes(4) and peer["source_ip"] == LOCAL and peer["tcp_eof"]
        if error is not None:
            assert result.returncode == 1 and not result.stdout and error in result.stderr
            (root / f"{mode}.txt").write_text(result.stderr, encoding="utf-8")
            continue
        assert result.returncode == 0 and not result.stderr, (result.stdout, result.stderr)
        (root / f"{mode}.json").write_text(result.stdout, encoding="utf-8")
        report = json.loads(result.stdout)
        assert report["transport"] == "tcp" and report["invalid_replies"] == 0 and not report["limit_reached"]
        device, = report["devices"]
        assert device["source"] == f"{adapter}:44818" and device["advertised_endpoint"] == "127.0.0.9:44819"
        assert device["identity"]["serial"] == 0x12345678 and device["identity"]["name"] == "TCP Loopback Adapter"
        assert device["state"] == 3 and device["protocol_version"] == 1
    for args in (["--tcp"], ["255.255.255.255", "--tcp"]):
        result = subprocess.run([exe, "discover", LOCAL, *args], capture_output=True, timeout=5)
        assert result.returncode == 1 and b"TCP discovery requires" in result.stderr
    print("TCP ListIdentity passed fragmented replies, deduplication, endpoint handling, and error cases.")


def check_class_info(exe, root):
    for case, mode, route, exit_code in (
        ("direct", "class-info", None, 0),
        ("routed", "class-info", "1/3", 0),
        ("router-rejected", "class-info", "1/7", 1),
        ("bad-list", "class-info-malformed", None, 1),
        ("empty-lists", "class-info-empty", None, 0),
    ):
        command = [exe, "class-info", LOCAL, LOCAL, "0x01"]
        if route:
            command.extend(("--route", route))
        result, peer = with_adapter(root, f"class-info-{case}", command, mode)
        assert result.returncode == exit_code and not result.stderr, (result.stdout, result.stderr)
        report = json.loads(result.stdout)
        (root / f"class-info-{case}.json").write_text(result.stdout, encoding="utf-8")
        assert report["class"] == 1 and report.get("route") == route
        replies = report["results"]
        assert [row["path"] for row in replies] == [
            {"class": 1, "instance": 0, "attribute": idx} for idx in range(1, 8)
        ]
        assert peer["class_attributes"] == list(range(1, 8))
        assert peer["registrations"] == 1 and peer["unregistered"] and not peer["forward_close"]
        assert report["optional_instance_attributes"] == {
            "router-rejected": None, "bad-list": None, "empty-lists": [],
        }.get(case, [3, 0x100])
        assert report["optional_services"] == {
            "router-rejected": None, "routed": None, "empty-lists": [],
        }.get(case, [1, 14])
        if case == "router-rejected":
            assert peer["route_hex"] == "0107"
            assert all(row["reply_from"] == "router" and row["extended_status"] == [0x0311]
                       and row["status"] == "cip_rejected" for row in replies)
            continue
        assert [replies[i]["decoded"] for i in (0, 1, 2, 5, 6)] == ["2", "1", "1", "7", "256"]
        if case == "bad-list":
            assert replies[3]["status"] == "success"
            assert replies[3]["decoded"] is None and replies[3]["data_hex"] == "02 00 03 00"
            assert "declares 2 IDs" in replies[3]["decode_error"]
        elif case == "empty-lists":
            assert replies[3]["decoded"] == "[]"
        else:
            assert replies[3]["decoded"] == "[0x0003, 0x0100]"
        if route:
            assert peer["route_hex"] == "0103"
            assert all(row["bridge"] == LOCAL and row["reply_from"] == "target" for row in replies)
            assert replies[4]["status"] == "cip_rejected" and replies[4]["general_status"] == 0x14
            assert replies[4]["extended_status"] == [0x0302]
        elif case == "empty-lists":
            assert replies[4]["decoded"] == "[]"
        else:
            assert replies[4]["decoded"] == "[0x0001, 0x000E]"

    result = subprocess.run([exe, "class-info", LOCAL, LOCAL, "0"], capture_output=True,
                            text=True, timeout=4, creationflags=NO_WINDOW)
    assert result.returncode == 1 and "CIP class and attribute IDs must be nonzero" in result.stderr


def check_port_info(exe, root):
    for case, instance, mode, route, exit_code in (
        ("directory", 0, "port-info", None, 0),
        ("routed", 1, "port-info", "1/3", 0),
        ("optional", 1, "port-info-optional", None, 0),
        ("malformed", 1, "port-info-malformed", None, 1),
        ("router-rejected", 0, "port-info", "1/7", 1),
    ):
        command = [exe, "port-info", LOCAL, LOCAL, str(instance)]
        if route:
            command.extend(("--route", route))
        result, peer = with_adapter(root, f"port-info-{case}", command, mode)
        assert result.returncode == exit_code and not result.stderr, (result.stdout, result.stderr)
        report = json.loads(result.stdout)
        (root / f"port-info-{case}.json").write_text(result.stdout, encoding="utf-8")
        assert (report["class"], report["instance"], report.get("route")) == (0xF4, instance, route)
        assert peer["registrations"] == 1 and peer["unregistered"] and not peer["forward_close"]
        ids = [2, 3, 8, 9] if instance == 0 else [1, 2, 3, 4, 7, 10]
        assert peer["port_reads"] == [[instance, idx] for idx in ids]
        assert [row["path"] for row in report["results"]] == [
            {"class": 0xF4, "instance": instance, "attribute": idx} for idx in ids
        ]
        replies = dict(zip(ids, report["results"]))
        if case == "router-rejected":
            assert peer["route_hex"] == "0107"
            assert all(row["reply_from"] == "router" and row["extended_status"] == [0x0311]
                       for row in replies.values())
            continue
        if instance == 0:
            assert replies[8]["decoded"] == "1"
            assert replies[9]["decoded"] == "[type 0 / port 0, type 4 / port 300, type 1 / port 1]"
            continue
        assert [replies[idx]["decoded"] for idx in (1, 2, 3, 4)] == ["4", "300", "20 F5 24 01", "Uplink"]
        if case == "malformed":
            assert replies[7]["data_hex"] == "1F 03 2C 01 00 80 FE"
            assert "padding" in replies[7]["decode_error"] and replies[7]["decoded"] is None
        else:
            assert replies[7]["decoded"] == "300/hex:0080FE"
        if case == "optional":
            assert replies[10]["general_status"] == 0x14 and replies[10]["extended_status"] == [0x0302]
        else:
            assert replies[10]["decoded"] == (
                "0x80000017 [Incoming unconnected, Outgoing unconnected, Incoming Class 0/1, Incoming Class 2/3]"
            )
        if route:
            assert peer["route_hex"] == "0103"
            assert all(row["reply_from"] == "target" for row in replies.values())
    print("Port Object directory, routed port details, and partial or malformed replies passed.")


def check_tcpip_info(exe, root):
    for case, mode, route, exit_code in (
        ("direct", "tcpip-info", None, 0),
        ("routed", "tcpip-info-optional", "1/3", 0),
        ("malformed", "tcpip-info-malformed", None, 1),
    ):
        command = [exe, "tcpip-info", LOCAL, LOCAL, "1"]
        if route:
            command.extend(("--route", route))
        result, peer = with_adapter(root, f"tcpip-info-{case}", command, mode)
        assert result.returncode == exit_code and not result.stderr, (result.stdout, result.stderr)
        report = json.loads(result.stdout)
        (root / f"tcpip-info-{case}.json").write_text(result.stdout, encoding="utf-8")
        assert (report["class"], report["instance"], report.get("route")) == (0xF5, 1, route)
        assert "network_diagnostics" not in report
        assert peer["registrations"] == 1 and peer["unregistered"] and not peer["forward_close"]
        assert peer["tcpip_attributes"] == list(range(1, 7))
        assert peer["route_hex"] == ("0103" if route else "")
        replies = report["results"]
        assert [row["path"] for row in replies] == [
            {"class": 0xF5, "instance": 1, "attribute": idx} for idx in range(1, 7)
        ]
        assert [row["decoded"] for row in replies[:4]] == [
            "0x00000001", "0x00000015", "0x00000012 [DHCP]", "20 F6 24 01",
        ]
        if case == "malformed":
            assert replies[4]["decoded"] is None
            assert replies[4]["data_hex"].endswith("08 00 6C 61 62")
            assert "Domain name length" in replies[4]["decode_error"]
        else:
            assert replies[4]["decoded"] == (
                "IP 192.0.2.10, Mask 255.255.255.0, Gateway 192.0.2.1, "
                "Primary DNS 198.51.100.53, Secondary DNS 203.0.113.7, Domain lab"
            )
        if route:
            assert all(row["reply_from"] == "target" for row in replies)
            assert (replies[5]["general_status"], replies[5]["extended_status"]) == (0x14, [0x0302])
        else:
            assert replies[5]["decoded"] == "bench"
    result = subprocess.run([exe, "tcpip-info", LOCAL, LOCAL, "0"], capture_output=True, timeout=5)
    assert result.returncode != 0 and b"nonzero instance" in result.stderr
    print("TCP/IP Interface inspection passed direct, routed optional, and malformed replies.")


def check_tcpip_diagnostics(exe, root):
    for case, mode, options, code in (
        ("direct", "tcpip-info-diagnostics", ["--diagnostics"], 0),
        ("routed-optional", "tcpip-info-diagnostics-optional", ["--route", "1/3", "--diagnostics"], 0),
        ("malformed", "tcpip-info-diagnostics-malformed", ["--diagnostics"], 1),
    ):
        command = [exe, "tcpip-info", LOCAL, LOCAL, "1", *options]
        result, peer = with_adapter(root, f"tcpip-diagnostics-{case}", command, mode)
        assert result.returncode == code and not result.stderr, (result.stdout, result.stderr)
        (root / f"tcpip-diagnostics-{case}.json").write_text(result.stdout, encoding="utf-8")
        report = json.loads(result.stdout)
        assert (report["class"], report["instance"]) == (0xF5, 1)
        assert peer["registrations"] == 1 and peer["unregistered"] and not peer["forward_close"]
        assert peer["tcpip_attributes"] == [1, 2, 3, 4, 5, 6, 8, 9, 13]
        assert [row["path"]["attribute"] for row in report["results"]] == peer["tcpip_attributes"]
        summary = report["network_diagnostics"]
        assert summary["multicast_pending"] is True
        ttl, multicast, timeout = report["results"][6:]
        if case == "malformed":
            assert summary["multicast_ttl"] is None and summary["multicast_configuration"] is None
            assert (ttl["data_hex"], ttl["decode_error"]) == ("03 00", "Multicast TTL requires one byte")
            assert multicast["data_hex"] == "01 00 20 00 12 09 C1"
            assert multicast["decode_error"] == "Multicast address allocation requires eight bytes"
            assert summary["encapsulation_inactivity_timeout_seconds"] == 0
            assert timeout["decoded"] == "0 s (disabled)"
        else:
            assert summary["multicast_ttl"] == 3
            assert summary["multicast_configuration"] == {
                "allocation_control": 1, "reserved": 0, "address_count": 32, "start_address": "239.193.9.18",
            }
            if case == "routed-optional":
                assert report["route"] == "1/3" and peer["route_hex"] == "0103"
                assert summary["encapsulation_inactivity_timeout_seconds"] is None
                assert (timeout["reply_from"], timeout["general_status"], timeout["extended_status"]) == (
                    "target", 0x14, [0x0302],
                )
            else:
                assert peer["route_hex"] == ""
                assert summary["encapsulation_inactivity_timeout_seconds"] == 10 and timeout["decoded"] == "10 s"
    print("TCP/IP multicast and TCP inactivity diagnostics passed direct, routed, and malformed checks.")


def check_acd_info(exe, root):
    for mode, route, code in (
        ("acd-info", None, 0),
        ("acd-info-probe", "1/3", 0),
        ("acd-info-clear", None, 0),
        ("acd-info-unsupported", "1/3", 0),
        ("acd-info-malformed", None, 1),
        ("acd-info-unknown-arp", None, 0),
        ("acd-info", "1/7", 1),
    ):
        case = "acd-router-rejected" if route == "1/7" else mode
        command = [exe, "acd-info", LOCAL, LOCAL, "1", *(("--route", route) if route else ())]
        result, peer = with_adapter(root, case, command, mode)
        assert result.returncode == code and not result.stderr, (result.stdout, result.stderr)
        (root / f"{case}.json").write_text(result.stdout, encoding="utf-8")
        report = json.loads(result.stdout)
        assert (report["class"], report["instance"], report.get("route")) == (0xF5, 1, route)
        assert peer["registrations"] == 1 and peer["unregistered"] and not peer["forward_close"]
        assert peer["route_hex"] == {"1/3": "0103", "1/7": "0107", None: ""}[route]
        flags = report["address_conflict_detection"]
        assert "network_diagnostics" not in report
        rows = report["results"]
        assert peer["acd_attributes"] == [1, 2, 10, 11]
        assert [row["path"]["attribute"] for row in rows] == peer["acd_attributes"]
        if route == "1/7":
            assert all((row["reply_from"], row["extended_status"]) == ("router", [0x0311]) for row in rows)
            assert all(value is None for value in flags.values())
            continue
        last = flags["last_conflict"]
        expected_conflict = mode not in ("acd-info-clear", "acd-info-unsupported")
        assert flags["conflict_detected"] == flags["fault"] == expected_conflict
        assert flags["capable"] == (mode != "acd-info-unsupported")
        if mode == "acd-info-unsupported":
            assert flags["enabled"] is None and last is None
            assert [row["general_status"] for row in rows[2:]] == [0x14, 0x14]
            assert [row["reply_from"] for row in rows[2:]] == ["target", "target"]
        elif mode == "acd-info-malformed":
            assert flags["enabled"] is None and last is None
            assert rows[2]["data_hex"] == "02" and "BOOL value" in rows[2]["decode_error"]
            assert len(bytes.fromhex(rows[3]["data_hex"])) == 34
            assert rows[3]["decode_error"] == "Last address conflict requires 35 bytes, got 34"
        else:
            assert len(bytes.fromhex(last["arp_pdu_hex"])) == 28
            assert flags["enabled"] == expected_conflict
            if mode == "acd-info-clear":
                assert last["activity_code"] == 0 and last["remote_mac"] is None and last["arp_ipv4"] is None
                assert rows[3]["decoded"] == "No conflict recorded"
            else:
                assert last["remote_mac"] == "02:12:34:56:78:9A"
                if mode == "acd-info-unknown-arp":
                    assert last["arp_ipv4"] is None and last["arp_pdu_hex"].startswith("00 02")
                else:
                    probe = mode == "acd-info-probe"
                    assert last["activity_code"] == (1 if probe else 2)
                    assert last["arp_ipv4"] == {
                        "opcode": 1 if probe else 2,
                        "sender_ip": "0.0.0.0" if probe else "192.0.2.23",
                        "target_ip": "198.51.100.37",
                    }
    print("Address conflict inspection passed direct and routed reads, saved ARP, unsupported and malformed replies.")


def check_link_info(exe, root):
    for name, mode, instance, route, exit_code in (
        ("direct", "link-info", 1, None, 0),
        ("routed-optional", "link-info-optional", 2, "1/3", 0),
        ("malformed", "link-info-malformed", 1, None, 1),
    ):
        command = [exe, "link-info", LOCAL, LOCAL, str(instance)]
        if route:
            command.extend(("--route", route))
        result, peer = with_adapter(root, f"link-info-{name}", command, mode)
        assert result.returncode == exit_code and not result.stderr, (result.stdout, result.stderr)
        report = json.loads(result.stdout)
        (root / f"link-info-{name}.json").write_text(result.stdout, encoding="utf-8")
        assert (report["class"], report["instance"], report.get("route")) == (0xF6, instance, route)
        assert "port_details" not in report
        assert peer["registrations"] == 1 and peer["unregistered"] and not peer["forward_close"]
        assert peer["link_reads"] == [[instance, attr] for attr in range(1, 6)]
        assert peer["route_hex"] == ("0103" if route else "")
        speed, flags, mac, interface, media = report["results"]
        assert mac["decoded"] == "02:AB:CD:10:20:30"
        if route:
            assert speed["decoded"] == "0 Mb/s"
            assert flags["decoded"] == "0x00000002 [Link down, negotiation status 0]"
            assert (media["reply_from"], media["general_status"], media["extended_status"]) == (
                "target", 0x14, [0x0302],
            )
        else:
            assert speed["decoded"] == "1000 Mb/s"
            assert flags["decoded"] == (
                "0x80000077 [Link up, full duplex, negotiation status 5, "
                "link changes require reset, local hardware fault]"
            )
            assert "FCS errors 21, Single collisions 22" in media["decoded"]
            assert media["decoded"].endswith("MAC receive errors 31")
        if name == "malformed":
            assert len(bytes.fromhex(interface["data_hex"])) == 43 and interface["decoded"] is None
            assert "requires 44 bytes" in interface["decode_error"]
        else:
            assert interface["decoded"].startswith("Input octets 4294967295, Input unicast packets 1")
            assert interface["decoded"].endswith("Output errors 2147483650")
    result = subprocess.run([exe, "link-info", LOCAL, LOCAL, "0"], capture_output=True, timeout=5)
    assert result.returncode != 0 and b"nonzero instance" in result.stderr
    print("Ethernet Link diagnostics passed direct, routed optional, and malformed replies.")


def check_link_port_details(exe, root):
    for case, mode, instance, route, code in (
        ("direct", "link-info-details", 1, None, 0),
        ("routed", "link-info-details-optional", 2, "1/3", 0),
        ("malformed", "link-info-details-malformed", 1, None, 1),
    ):
        options = ("--route", route, "--port-details") if route else ("--port-details",)
        command = [exe, "link-info", LOCAL, LOCAL, str(instance), *options]
        result, peer = with_adapter(root, f"link-port-details-{case}", command, mode, encoding="utf-8")
        assert result.returncode == code and not result.stderr, (result.stdout, result.stderr)
        (root / f"link-port-details-{case}.json").write_text(result.stdout, encoding="utf-8")
        report = json.loads(result.stdout)
        assert (report["class"], report["instance"], report.get("route")) == (0xF6, instance, route)
        assert peer["link_reads"] == [[instance, attr] for attr in range(1, 12)]
        assert peer["registrations"] == 1 and peer["unregistered"] and not peer["forward_close"]
        assert peer["route_hex"] == ("0103" if route else "")
        rows = report["results"]
        assert [row["path"]["attribute"] for row in rows] == list(range(1, 12))
        details = report["port_details"]
        assert details["interface_type"] == (3 if route else 2)
        assert details["operational_state"] == (2 if route else 1)
        assert details["administrative_state"] == (None if route else 1)
        assert details["control"] == {
            "control_bits": 2 if route else 3, "auto_negotiate": not route,
            "forced_full_duplex": True if route else None, "forced_speed_mbps": 1000 if route else None,
        }
        if route:
            assert (rows[8]["reply_from"], rows[8]["general_status"], rows[8]["extended_status"]) == (
                "target", 0x14, [0x0302],
            )
            assert rows[5]["decoded"] == "0x0002 · Forced 1000 Mb/s full duplex"
        else:
            assert rows[5]["data_hex"] == "03 00 E8 03" and "Auto-negotiation enabled" in rows[5]["decoded"]
        if case == "malformed":
            assert details["label"] is None and details["capabilities"] is None
            assert rows[9]["data_hex"] == "06 50 6F 72 74"
            assert "Interface label length" in rows[9]["decode_error"]
            assert len(bytes.fromhex(rows[10]["data_hex"])) == 13
            assert "declare 3 speed/duplex entries" in rows[10]["decode_error"]
        else:
            assert details["label"] == ("Fiber" if route else "Port 1")
            assert details["capabilities"] == {
                "flags": 0x8000000F, "manual_setting_requires_reset": True, "auto_negotiate": True,
                "auto_mdix": True, "manual_speed_duplex": True,
                "speed_duplex_options": [
                    {"speed_mbps": speed, "duplex_code": duplex} for speed, duplex in ((10, 0), (100, 1), (1000, 1))
                ],
            }
    print("Ethernet Link port details passed direct and routed reads, two label formats, and malformed replies.")


def check_file_upload(exe, root):
    for case, route, error in (
        ("direct", None, None), ("single", None, None), ("exact", None, None),
        ("rollover", None, None), ("compressed", "1/3", None),
        ("oversize", None, "exceeds the 2097152-byte limit"),
        ("changed-size", None, "changed from"),
        ("rejected", "1/3", "CIP target rejected read"),
        ("wrong-sequence", None, "has sequence 2, expected 1"),
        ("bad-checksum", None, "checksum mismatch"),
    ):
        path = root / f"fetched-{case}.bin"
        command = [exe, "fetch-file", LOCAL, LOCAL, "0xC8", path]
        if route:
            command.extend(("--route", route))
        mode = "file-upload" if case == "direct" else f"file-upload-{case}"
        result, peer = with_adapter(root, f"fetch-{case}", command, mode, encoding="utf-8", timeout=45)
        assert peer["registrations"] == 1 and peer["unregistered"] and not peer["forward_close"]
        assert peer["route_hex"] == ("0103" if route else "")
        assert peer["file_upload_attributes"] == ([6] if case == "oversize" else [6, 11])
        if error:
            assert result.returncode == 1 and not result.stdout and error in result.stderr, (result.stdout, result.stderr)
            assert not path.exists()
            if case == "oversize":
                assert "file_upload_initiated" not in peer
            if case == "changed-size":
                assert peer["file_upload_initiated"] and "file_upload_requests" not in peer
            if case in ("wrong-sequence", "rejected"):
                assert peer["file_upload_requests"] == [0, 1]
            (root / f"fetch-{case}.stderr.txt").write_text(result.stderr, encoding="utf-8")
            continue
        assert result.returncode == 0 and not result.stderr, (result.stdout, result.stderr)
        (root / f"fetch-{case}.json").write_text(result.stdout, encoding="utf-8")
        report = json.loads(result.stdout)
        file = report["file"]
        expected = file_upload_payload(mode)
        assert path.read_bytes() == expected and Path(report["saved_path"]) == path
        assert (file["instance"], file["size_bytes"], file["route"]) == (200, len(expected), route)
        assert file["checksum_word"] == (-sum(expected)) & 0xFFFF
        assert file["encoding_format"] == (None if case == "exact" else int(case == "compressed"))
        assert file["transfer_packets"] == len(expected) // file["negotiated_block_bytes"] + 1
        assert peer["file_upload_requests"] == [index & 0xFF for index in range(file["transfer_packets"])]
        if case == "rollover":
            assert file["transfer_packets"] == 257
        if case == "compressed":
            check_gzip_eds(exe, root, path)
    path = root / "existing.eds"
    path.write_bytes(b"original")
    command = [exe, "fetch-file", LOCAL, LOCAL, "0xC8", path]
    result = subprocess.run(command, capture_output=True, timeout=5, creationflags=NO_WINDOW)
    assert result.returncode == 1 and b"Output already exists" in result.stderr and path.read_bytes() == b"original"
    print("File upload passed sequence wrap, checksum, raw compression, routing, and create-new validation.")


def check_gzip_eds(exe, root, fetched):
    plain = PROFILE.with_suffix(".eds")

    def load(path):
        return subprocess.run([exe, "eds", path], capture_output=True, encoding="utf-8",
                              timeout=10, creationflags=NO_WINDOW)

    baseline = load(plain)
    assert baseline.returncode == 0 and not baseline.stderr, baseline.stderr
    bundle = load(fetched)
    assert bundle.returncode == 0 and not bundle.stderr, bundle.stderr
    assert tomllib.loads(bundle.stdout) == tomllib.loads(baseline.stdout)
    first = gzip_member(plain.read_bytes(), "one.eds")
    icon = gzip_member(b"icon", "one.ico")
    for case, data, error in (
        ("unnamed", gzip_member(plain.read_bytes()), None),
        ("icon-first", icon + first, None),
        ("utf16", gzip_member(plain.read_text("ascii").encode("utf-16"), "unicode.eds"), None),
        ("truncated-icon", first + icon[:-1], "Invalid EDS gzip member 2"),
        ("bad-icon-crc", first + icon[:-8] + bytes([icon[-8] ^ 1]) + icon[-7:], "Invalid EDS gzip member 2"),
        ("trailing", first + b"extra bytes", "Invalid EDS gzip header in member 2"),
        ("ambiguous", first + gzip_member(plain.read_bytes(), "two.EDS"), "multiple .eds members"),
        ("missing", icon, "no .eds member"),
        ("too-many", first + icon * 16, "exceeds 16 members"),
        ("expanded-too-far", first + gzip_member(bytes(8 * 1024 * 1024), "big.ico"), "expands beyond 8 MiB"),
        ("source-too-large", first + bytes(8 * 1024 * 1024), "Compressed EDS source exceeds 8 MiB"),
    ):
        path = root / f"eds-{case}.bin"
        path.write_bytes(data)
        result = load(path)
        if error:
            assert result.returncode == 1 and error in result.stderr and not result.stdout, result
        else:
            assert result.returncode == 0 and not result.stderr, result
            assert tomllib.loads(result.stdout) == tomllib.loads(baseline.stdout)

    print("Gzip EDS import matched plain profiles and rejected corrupt, ambiguous, or oversized bundles.")


def check_file_object(exe, root):
    attrs = [1, 2, 3, 4, 5, 6, 7, 10, 11]
    for case, instance, route, code in (
        ("directory", 0, None, 0), ("empty", 0, None, 0), ("unavailable", 0, None, 1), ("truncated", 0, None, 1),
        ("duplicate", 0, None, 1), ("metadata", 200, None, 0),
        ("partial", 300, "1/3", 0), ("malformed", 200, None, 1),
    ):
        command = [exe, "file-info", LOCAL, LOCAL, str(instance)]
        if route:
            command.extend(("--route", route))
        mode = "file-info" if case in ("directory", "metadata") else f"file-info-{case}"
        result, peer = with_adapter(root, f"file-info-{case}", command, mode, encoding="utf-8")
        assert result.returncode == code and not result.stderr, (result.stdout, result.stderr)
        (root / f"file-info-{case}.json").write_text(result.stdout, encoding="utf-8")
        report = json.loads(result.stdout)
        assert (report["class"], report["instance"], report.get("route")) == (0x37, instance, route)
        assert peer["registrations"] == 1 and peer["unregistered"] and not peer["forward_close"]
        assert peer["route_hex"] == ("0103" if route else "")
        rows = {row["path"]["attribute"]: row for row in report["results"]}
        assert list(rows) == ([32] if instance == 0 else attrs)
        assert peer["file_reads"] == [[instance, attribute] for attribute in rows]
        if instance == 0:
            entries = report["directory"]
            if case == "directory":
                assert [entry["instance"] for entry in entries] == [200, 300]
                names = entries[0]["file_names"]
                assert [(name["language"], name["text"]) for name in names] == [("fra", "Pesée.eds"), ("eng", "Scale.eds")]
                unknown, = entries[1]["file_names"]
                assert unknown["character_set"] == 999 and unknown["text"] is None and unknown["data_hex"] == "E1"
            elif case == "empty":
                assert entries == [] and rows[32]["bytes"] == 0
            elif case == "unavailable":
                assert entries is None and rows[32]["status"] == "cip_rejected" and rows[32]["general_status"] == 0x05
            else:
                assert entries is None and rows[32]["data_hex"]
                expected = "remaining file name bytes" if case == "truncated" else "duplicate file directory instance 200"
                assert expected in rows[32]["decode_error"]
            continue
        file = report["file"]
        assert (file["state_code"], file["format_version"], file["revision"]) == (2, 0x101, [2, 7])
        assert (file["access_rule"], file["encoding_format"]) == (1, 1)
        assert file["file_names"][1]["text"] == "Scale.eds" and rows[4]["decoded"] == "Scale.eds"
        if case == "malformed":
            assert file["size_bytes"] is None and file["instance_names"] is None
            assert "four-byte UDINT" in rows[6]["decode_error"] and rows[6]["bytes"] == 3
            assert "Unsupported STRINGI string type 0xD5" in rows[2]["decode_error"]
        else:
            assert file["size_bytes"] == 70123 and file["instance_names"][0]["text"] == "Electronic Data Sheet"
        if route:
            assert file["checksum_word"] is None
            assert (rows[7]["reply_from"], rows[7]["general_status"], rows[7]["extended_status"]) == (
                "target", 0x14, [0x0302],
            )
        else:
            assert file["checksum_word"] == 0x8ACE and rows[7]["decoded"] == "0x8ACE"
    print("File Object directory and metadata passed direct and routed reads, localized names, and malformed replies.")


def check_lldp_management(exe, root):
    for case, route, code in (
        ("direct", None, 0), ("routed", "1/3", 0), ("reserved", None, 0),
        ("wide", None, 0), ("malformed", None, 1),
    ):
        command = [exe, "lldp-info", LOCAL, LOCAL, "1"]
        if route:
            command.extend(("--route", route))
        mode = "lldp-info" if case == "direct" else f"lldp-info-{case}"
        result, peer = with_adapter(root, f"lldp-info-{case}", command, mode, encoding="utf-8")
        assert result.returncode == code and not result.stderr, (result.stdout, result.stderr)
        (root / f"lldp-info-{case}.json").write_text(result.stdout, encoding="utf-8")
        report = json.loads(result.stdout)
        assert (report["class"], report["instance"], report.get("route")) == (0x109, 1, route)
        assert peer["registrations"] == 1 and peer["unregistered"] and not peer["forward_close"]
        assert peer["route_hex"] == ("0103" if route else "")
        assert peer["lldp_management_reads"] == list(range(1, 6))
        results = report["results"]
        assert [row["path"]["attribute"] for row in results] == list(range(1, 6))
        lldp = report["lldp"]
        if case == "reserved":
            assert lldp == {
                "enable": {"globally_enabled": False, "highest_link_instance": 0, "tx_configured_link_instances": []},
                "transmit_interval_seconds": 0, "transmit_hold_multiplier": 255,
                "datastore_flags": 0, "last_change_seconds": 0,
            }
            assert results[1]["decoded"] == "Reserved (0)" and results[2]["decoded"] == "Reserved (255)"
            continue
        if case == "malformed":
            for field, raw, row in zip(("enable", "transmit_interval_seconds", "transmit_hold_multiplier"),
                                       ("0A 00 17", "01", ""), results[:3]):
                assert lldp[field] is None and row["data_hex"] == raw and row["decode_error"]
            assert lldp["last_change_seconds"] == 0x01020304
            continue
        enable = lldp["enable"]
        assert enable["globally_enabled"] == (not route)
        assert enable["highest_link_instance"] == (17 if case == "wide" else 9)
        assert lldp["transmit_interval_seconds"] == 257 and lldp["transmit_hold_multiplier"] == 4
        if case == "wide":
            assert enable["tx_configured_link_instances"] == list(range(1, 18))
            assert results[0]["decoded"].endswith("and 5 more")
        elif route:
            assert enable["tx_configured_link_instances"] == [1, 2, 4, 8]
        else:
            assert enable["tx_configured_link_instances"] == [1, 2, 4, 8, 9]
        if route:
            assert lldp["datastore_flags"] == 0x4002 and results[3]["decoded"] == "0x4002 · SNMP"
            assert lldp["last_change_seconds"] is None
            assert (results[4]["reply_from"], results[4]["general_status"], results[4]["extended_status"]) == (
                "target", 0x14, [0x0302],
            )
        else:
            assert lldp["datastore_flags"] == 0x800B and lldp["last_change_seconds"] == 0x01020304
            assert results[3]["decoded"] == "0x800B · CIP LLDP Data Table, SNMP, RESTCONF YANG"
    result = subprocess.run([exe, "lldp-info", LOCAL, LOCAL, "0"], capture_output=True, timeout=5)
    assert result.returncode == 1 and b"requires a nonzero instance" in result.stderr
    print("LLDP Management passed direct and routed reads, port bitmaps, datastore flags, and malformed replies.")


def check_lldp_neighbor(exe, root):
    command = [exe, "list-instances", LOCAL, LOCAL, "0x10A", "--route", "1/3"]
    result, peer = with_adapter(root, "lldp-neighbor-list", command, "lldp-neighbor")
    assert result.returncode == 0 and not result.stderr, (result.stdout, result.stderr)
    (root / "lldp-neighbor-list.json").write_text(result.stdout, encoding="utf-8")
    page = json.loads(result.stdout)
    assert page["instance_ids"] == [7, 300] and page["next_after"] is None
    assert peer["lldp_listed"] and peer["route_hex"] == "0103"
    assert peer["registrations"] == 1 and peer["unregistered"] and not peer["forward_close"]

    for case, route, code in (
        ("direct", None, 0), ("optional", "1/3", 0), ("empty", None, 0), ("malformed", None, 1),
    ):
        command = [exe, "lldp-neighbor", LOCAL, LOCAL, "300"]
        if route:
            command.extend(("--route", route))
        mode = "lldp-neighbor" if case == "direct" else f"lldp-neighbor-{case}"
        result, peer = with_adapter(root, f"lldp-neighbor-{case}", command, mode, encoding="utf-8")
        assert result.returncode == code and not result.stderr, (result.stdout, result.stderr)
        (root / f"lldp-neighbor-{case}.json").write_text(result.stdout, encoding="utf-8")
        report = json.loads(result.stdout)
        assert (report["class"], report["instance"], report.get("route")) == (0x10A, 300, route)
        assert peer["lldp_reads"] == list(range(1, 10))
        assert peer["registrations"] == 1 and peer["unregistered"] and not peer["forward_close"]
        assert peer["route_hex"] == ("0103" if route else "")
        rows = report["results"]
        assert [row["path"]["attribute"] for row in rows] == list(range(1, 10))
        neighbor = report["neighbor"]
        assert neighbor["ttl_seconds"] == 120 and neighbor["last_change_raw"] == 5001
        assert neighbor["system_capabilities"] == {"supported_mask": 0x94, "enabled_mask": 4}
        if case == "empty":
            assert neighbor["local_link_instance"] == 0 and neighbor["mac_address"] is None
            assert neighbor["interface_label"] == "" and neighbor["cip_identity"] is None
            assert neighbor["management_ipv4"] == [] and rows[5]["data_hex"] == "00"
            assert neighbor["ethernet_preemption"]["additional_fragment_size_bytes"] is None
            continue
        assert neighbor["local_link_instance"] == 2
        assert neighbor["mac_address"] == "02:14:6B:34:12:04"
        assert neighbor["ethernet_preemption"] == {
            "supported": True, "enabled": True, "active": False,
            "additional_fragment_size_code": 2, "additional_fragment_size_bytes": 192,
        }
        if case == "malformed":
            assert neighbor["interface_label"] is None and neighbor["cip_identity"] is None
            assert neighbor["management_ipv4"] is None
            assert rows[5]["data_hex"] == "02 C0 00 02 29"
            assert "SHORT_STRING" in rows[2]["decode_error"]
            assert "IPv4 address count" in rows[5]["decode_error"]
            assert "requires 12 bytes" in rows[6]["decode_error"]
            continue
        assert neighbor["interface_label"] == "Lab-Switch Port 4"
        assert neighbor["cip_identity"] == {
            "vendor_id": 0x1234, "device_type": 12, "product_code": 0x190,
            "major": 2, "minor": 7, "serial": 0x89ABCDEF,
        }
        if route:
            assert neighbor["management_ipv4"] is None
            assert (rows[5]["reply_from"], rows[5]["general_status"], rows[5]["extended_status"]) == (
                "target", 0x14, [0x0302],
            )
        else:
            assert neighbor["management_ipv4"] == ["192.0.2.41", "198.51.100.5"]
            assert rows[5]["data_hex"] == "02 C0 00 02 29 C6 33 64 05"
    result = subprocess.run([exe, "lldp-neighbor", LOCAL, LOCAL, "0"], capture_output=True, timeout=5)
    assert result.returncode == 1 and b"requires a nonzero instance" in result.stderr
    print("LLDP neighbor inspection passed instance listing, direct and routed reads, empty fields, and malformed replies.")


def check_dlr_info(exe, root):
    for case, route, details, code in (
        ("basic", None, False, 0), ("routed", "1/3", True, 0),
        ("details", None, True, 0), ("empty", None, False, 0), ("malformed", None, False, 1),
    ):
        instance = 2 if route else 1
        command = [exe, "dlr-info", LOCAL, LOCAL, str(instance)]
        if route:
            command.extend(("--route", route))
        if details:
            command.append("--supervisor-details")
        mode = {
            "routed": "dlr-info-optional", "empty": "dlr-info-empty", "malformed": "dlr-info-malformed",
        }.get(case, "dlr-info")
        result, peer = with_adapter(root, f"dlr-info-{case}", command, mode, encoding="utf-8")
        assert result.returncode == code and not result.stderr, (result.stdout, result.stderr)
        (root / f"dlr-info-{case}.json").write_text(result.stdout, encoding="utf-8")
        report = json.loads(result.stdout)
        assert (report["class"], report["instance"], report.get("route")) == (0x47, instance, route)
        attrs = [1, 2, 10, 12] + ([3, 5, 6, 7, 8, 11] if details else [])
        assert peer["dlr_attributes"] == attrs and peer["dlr_instance"] == instance
        assert peer["route_hex"] == ("0103" if route else "")
        assert peer["registrations"] == 1 and peer["unregistered"] and not peer["forward_close"]
        rows = {row["path"]["attribute"]: row for row in report["results"]}
        assert list(rows) == attrs
        dlr = report["dlr"]
        assert dlr["capability_flags"] == 0x800000A2
        assert "supervisor capable" in rows[12]["decoded"]
        if case == "malformed":
            assert dlr["network_status_code"] is None and dlr["active_supervisor"] is None
            assert rows[2]["data_hex"] == "04 00" and "one-byte USINT" in rows[2]["decode_error"]
            assert len(bytes.fromhex(rows[10]["data_hex"])) == 9 and "six-byte MAC" in rows[10]["decode_error"]
            continue
        if case == "empty":
            assert dlr["network_status_code"] == 5 and rows[2]["decoded"] == "Unknown (5)"
            assert dlr["topology_code"] == 0
            assert dlr["active_supervisor"] == {"ipv4": None, "mac_address": None}
            assert rows[10]["decoded"] == "No address reported"
            continue
        assert dlr["topology_code"] == 1 and dlr["network_status_code"] == 1
        assert rows[2]["decoded"] == "Ring fault (1)"
        assert dlr["active_supervisor"] == {"ipv4": "192.0.2.5", "mac_address": "02:11:22:33:44:55"}
        if details:
            assert dlr["supervisor_status_code"] == 1 and dlr["fault_count"] == 0x1234
            assert dlr["participant_count"] == 0 and dlr["active_supervisor_precedence"] == 240
            assert dlr["last_active_port_1"] == {"ipv4": "192.0.2.10", "mac_address": None}
            if route:
                assert dlr["last_active_port_2"] is None
                assert (rows[7]["reply_from"], rows[7]["general_status"], rows[7]["extended_status"]) == (
                    "target", 0x14, [0x0302],
                )
            else:
                assert dlr["last_active_port_2"] == {"ipv4": None, "mac_address": "02:00:00:00:00:07"}
        else:
            assert dlr["fault_count"] is None and dlr["participant_count"] is None
    result = subprocess.run([exe, "dlr-info", LOCAL, LOCAL, "0"], capture_output=True, timeout=5)
    assert result.returncode == 1 and b"requires a nonzero instance" in result.stderr
    print("DLR inspection passed direct and routed reads, fault endpoints, unavailable fields, and malformed replies.")


def check_dlr_participants(exe, root):
    for case, route, before, after, returned, status in (
        ("stable", None, 3, 3, 3, "counts_match"),
        ("large", None, 55, 55, 55, "counts_match"),
        ("changed", "1/3", 2, 4, 3, "counts_changed"),
        ("mismatch", None, 4, 4, 3, "count_mismatch"),
        ("empty", None, 0, 0, 0, "counts_match"),
        ("malformed", None, 3, 3, None, "unavailable"),
        ("rejected", "1/3", 3, 3, None, "unavailable"),
        ("no-count", None, None, None, 3, "unavailable"),
        ("overflow", None, 3, 3, 2, "count_mismatch"),
    ):
        instance = 2 if route else 1
        command = [exe, "dlr-participants", LOCAL, LOCAL, str(instance)]
        if route:
            command.extend(("--route", route))
        mode = "dlr-participants" if case == "stable" else f"dlr-participants-{case}"
        result, peer = with_adapter(root, f"dlr-participants-{case}", command, mode, encoding="utf-8")
        assert result.returncode == (0 if status == "counts_match" else 1) and not result.stderr, (
            result.stdout, result.stderr,
        )
        (root / f"dlr-participants-{case}.json").write_text(result.stdout, encoding="utf-8")
        report = json.loads(result.stdout)
        assert (report["class"], report["instance"], report.get("route")) == (0x47, instance, route)
        assert peer["registrations"] == 1 and peer["unregistered"] and not peer["forward_close"]
        assert peer["dlr_participant_attributes"] == [8, 9, 8] and peer["dlr_instance"] == instance
        assert peer["route_hex"] == ("0103" if route else "")
        rows = report["results"]
        assert [row["path"]["attribute"] for row in rows] == [8, 9, 8]
        parsed = report["participant_list"]
        assert (parsed["count_before"], parsed["count_after"], parsed["returned_count"], parsed["count_status"]) == (
            before, after, returned, status,
        )
        if returned == 3:
            assert parsed["entries"] == [
                {"ipv4": "198.51.100.70", "mac_address": "02:11:22:33:44:55"},
                {"ipv4": None, "mac_address": "02:11:22:33:44:03"},
                {"ipv4": "192.0.2.4", "mac_address": None},
            ]
        if case == "large":
            assert len(parsed["entries"]) == 55 and len(bytes.fromhex(rows[1]["data_hex"])) == 550
            assert parsed["entries"][-1] == {"ipv4": "192.0.2.55", "mac_address": "02:00:00:00:20:37"}
        if case == "empty":
            assert parsed["entries"] == [] and rows[1]["bytes"] == 0
        if case == "malformed":
            assert parsed["entries"] is None and rows[1]["data_hex"].endswith(" AA")
            assert "Each record requires 10 bytes" in rows[1]["decode_error"]
        if case == "rejected":
            assert parsed["entries"] is None
            assert (rows[1]["reply_from"], rows[1]["general_status"], rows[1]["extended_status"]) == (
                "target", 0x11, [0x0302],
            )
        if case == "overflow":
            assert "capacity exceeded" in parsed["list_issue"]
            assert len(parsed["entries"]) == 2 and rows[1]["data_hex"].endswith("FF " * 9 + "FF")
    result = subprocess.run([exe, "dlr-participants", LOCAL, LOCAL, "0"], capture_output=True, timeout=5)
    assert result.returncode == 1 and b"requires a nonzero instance" in result.stderr
    print("DLR participant reads passed count checks, ordered node decoding, empty lists, and partial replies.")


def check_dlr_paging(exe, root):
    complete = [[1, 32], [33, 32], [65, 6]]
    for case, route, requests, returned, count_status in (
        ("complete", None, complete, 70, "counts_match"),
        ("empty", None, [], 0, "counts_match"),
        ("short", "1/3", [[1, 32], [14, 32], [46, 25]], 70, "counts_changed"),
        ("malformed", None, complete[:2], 32, "count_mismatch"),
        ("rejected", "1/3", complete[:2], 32, "count_mismatch"),
        ("exchange", None, complete[:2], 32, "unavailable"),
        ("stalled", None, complete[:2], 32, "count_mismatch"),
        ("overflow", None, complete[:2], 33, "count_mismatch"),
        ("limit", None, [[first, 32] for first in range(1, 1025, 32)], 1024, "count_mismatch"),
    ):
        command = [exe, "dlr-participants", LOCAL, LOCAL, "1", "--paged"]
        if route:
            command.extend(("--route", route))
        mode = "dlr-paged" if case == "complete" else f"dlr-paged-{case}"
        result, peer = with_adapter(root, f"dlr-paged-{case}", command, mode, encoding="utf-8")
        assert not result.stderr and result.returncode == (0 if count_status == "counts_match" else 1), (
            result.stdout, result.stderr,
        )
        (root / f"dlr-paged-{case}.json").write_text(result.stdout, encoding="utf-8")
        report = json.loads(result.stdout)
        assert report["list_service"] == "Get_Member" and report.get("route") == route
        assert peer["registrations"] == 1 and peer["unregistered"] and not peer["forward_close"]
        assert peer["route_hex"] == ("0103" if route else "")
        assert peer["dlr_count_reads"] == (1 if case == "exchange" else 2)
        assert peer.get("dlr_page_requests", []) == requests
        assert [[page["first_member"], page["requested_count"]] for page in report["pages"]] == requests
        assert [row["path"]["attribute"] for row in report["results"]] == [8, 8]
        parsed = report["participant_list"]
        before = {"empty": 0, "limit": 1050}.get(case, 70)
        after = {"short": 71, "exchange": None}.get(case, before)
        assert (parsed["count_before"], parsed["count_after"], parsed["returned_count"], parsed["count_status"]) == (
            before, after, returned, count_status,
        )
        assert [node["mac_address"] for node in parsed["entries"]] == [
            f"02:00:00:20:{node >> 8:02X}:{node & 0xFF:02X}" for node in range(1, returned + 1)
        ]
        if case == "short":
            assert [page["returned_count"] for page in report["pages"]] == [13, 32, 25]
        if case == "malformed":
            last = report["pages"][-1]
            assert "first member 34, expected 33" in last["decode_error"] and last["data_hex"].startswith("20 00 22 00")
        if case == "rejected":
            last = report["pages"][-1]
            assert (last["reply_from"], last["general_status"], last["extended_status"]) == ("target", 0x0C, [0x0304])
        if case == "exchange":
            assert report["results"][-1]["status"] == "not_attempted"
            assert "Unexpected CIP reply service" in report["pages"][-1]["error"]
        if case == "stalled":
            assert "returned count 0" in report["pages"][-1]["decode_error"]
        if case == "overflow":
            assert "capacity exceeded" in parsed["list_issue"]
        if case == "limit":
            assert "32-page read limit" in parsed["list_issue"]
    print("DLR Get_Member paging passed sequential ranges, short pages, count changes, partial results, and limits.")


def check_time_sync(exe, root):
    attrs = [1, 2, 8, 18, 5, 6, 7, 12, 27]
    for case, mode, route, code in (
        ("direct", "time-sync", None, 0), ("routed", "time-sync-optional", "1/3", 0),
        ("empty", "time-sync-empty", None, 0), ("malformed", "time-sync-malformed", None, 1),
    ):
        command = [exe, "time-sync-info", LOCAL, LOCAL, "1"]
        if route:
            command.extend(("--route", route))
        result, peer = with_adapter(root, f"time-sync-{case}", command, mode, encoding="utf-8")
        assert result.returncode == code and not result.stderr, (result.stdout, result.stderr)
        (root / f"time-sync-{case}.json").write_text(result.stdout, encoding="utf-8")
        report = json.loads(result.stdout)
        assert (report["class"], report["instance"], report.get("route")) == (0x43, 1, route)
        assert peer["registrations"] == 1 and peer["unregistered"] and not peer["forward_close"]
        assert peer["route_hex"] == ("0103" if route else "")
        assert peer["time_sync_attributes"] == attrs
        rows = {row["path"]["attribute"]: row for row in report["results"]}
        assert list(rows) == attrs
        clock = report["time_sync"]
        assert clock["mean_path_delay_to_master_ns"] == 43210
        assert clock["steps_removed"] == (0 if case == "empty" else 258)
        if case == "malformed":
            for field, attribute, size, error in (
                ("synchronized", 2, 1, "one-byte BOOL"),
                ("offset_from_master_ns", 5, 7, "eight-byte LINT"),
                ("grandmaster", 8, 23, "24 bytes"),
                ("port_states", 12, 10, "count 3"),
            ):
                assert clock[field] is None and error in rows[attribute]["decode_error"]
                assert len(bytes.fromhex(rows[attribute]["data_hex"])) == size
            continue
        if case == "empty":
            assert clock["synchronized"] is False and clock["ptp_enabled"] is False
            assert clock["offset_from_master_ns"] == 0 and clock["domain_number"] == 0
            assert clock["grandmaster"]["clock_identity"] is None and clock["port_states"] == []
            assert rows[12]["data_hex"] == "00 00"
            continue
        assert clock["synchronized"] is True and clock["ptp_enabled"] is True
        assert clock["domain_number"] == 24 and clock["offset_from_master_ns"] == -123456789012
        assert rows[5]["decoded"] == "-123456789012 ns"
        assert clock["grandmaster"] == {
            "clock_identity": "02:11:22:FF:FE:33:44:55", "clock_class": 6, "time_accuracy_code": 0x22,
            "offset_scaled_log_variance": 0x1234, "current_utc_offset_raw": 37,
            "time_property_flags": 0x800C, "time_source_code": 0x20, "priority1": 64, "priority2": 128,
        }
        assert clock["port_states"] == [
            {"port_number": 1, "state_code": 9},
            {"port_number": 2, "state_code": 6},
            {"port_number": 257, "state_code": 0x0400},
        ]
        assert rows[12]["decoded"].splitlines()[-1].endswith("Unknown (1024)")
        if route:
            assert clock["max_offset_from_master_ns"] is None
            assert (rows[6]["reply_from"], rows[6]["general_status"], rows[6]["extended_status"]) == (
                "target", 0x14, [0x0302],
            )
        else:
            assert clock["max_offset_from_master_ns"] == 0x8100000000000280
    result = subprocess.run([exe, "time-sync-info", LOCAL, LOCAL, "0"], capture_output=True, timeout=5)
    assert result.returncode == 1 and b"requires a nonzero instance" in result.stderr
    print("CIP Sync inspection passed direct and routed reads, clock and port decoding, and unavailable or malformed fields.")


def check_connection_data(exe, root):
    for case, mode, route, triad, status in (
        ("number", "connection-data", None, False, None),
        ("routed-triad", "connection-data", "1/3", True, None),
        ("mismatch", "connection-data-mismatch", None, True, None),
        ("malformed", "connection-data-malformed", "1/3", False, None),
        ("unsupported", "connection-data-unsupported", None, False, 0x08),
        ("not-found", "connection-data-not-found", "1/3", True, 0x05),
        ("router-rejection", "connection-data", "1/7", False, 0x01),
    ):
        selector = "0xABCD:1:0x12345678" if triad else "0x1234"
        command = [exe, "connection-data", LOCAL, LOCAL, selector]
        if route:
            command.extend(("--route", route))
        result, peer = with_adapter(root, f"connection-data-{case}", command, mode)
        valid = case in ("number", "routed-triad")
        assert result.returncode == (0 if valid else 1) and not result.stderr, (result.stdout, result.stderr)
        (root / f"connection-data-{case}.json").write_text(result.stdout, encoding="utf-8")
        assert peer["registrations"] == 1 and peer["unregistered"] and not peer["forward_close"]
        assert peer["route_hex"] == {"1/3": "0103", "1/7": "0107", None: ""}[route]
        assert peer["connection_data_requests"] == [
            "570220062401cdab010078563412" if triad else "5602200624013412",
        ]
        report = json.loads(result.stdout)
        assert report["path"] == {"class": 6, "instance": 1, "attribute": None}
        assert report["route"] == route
        assert report["reply_from"] == ("router" if case == "router-rejection" else "target")
        expected_triad = {"connection_serial": 0xABCD, "originator_vendor": 1, "originator_serial": 0x12345678}
        assert report["query"] == ({"by": "triad", **expected_triad} if triad else {"by": "number", "number": 0x1234})
        assert report["service"] == ("Search_Connection_Data" if triad else "Get_Connection_Data")
        if valid:
            record = report["decoded"]
            assert (record["number"], record["state_code"]) == (0x1234, 3)
            assert (record["originator_port"], record["target_port"]) == (37, 19)
            assert record["triad"] == expected_triad
            for key, originator, target, multiplier, rpi, api in (
                ("o_to_t", 0x343A5678, 0xAB90EFEF, 3, 8000, 8100),
                ("t_to_o", 0xEE101010, 0x90919293, 4, 1000, 2000),
            ):
                assert record[key] == {
                    "originator_connection_id": originator, "target_connection_id": target,
                    "timeout_multiplier_code": multiplier, "reported_rpi_us": rpi, "reported_api_us": api,
                }
        elif status is not None:
            assert report["general_status"] == status and "decoded" not in report
            assert report["extended_status"] == ([0x0311] if route == "1/7" else [])
        else:
            assert report["decoded"] is None
            assert report["decode_error"] == {
                "malformed": "Connection data requires 56 bytes, got 55",
                "mismatch": "Returned connection identifiers differ from the requested connection",
            }[case]
            assert len(bytes.fromhex(report["data_hex"])) == (55 if case == "malformed" else 56)
    for selector, error in (
        ("65536", b"Connection number must fit in 16 bits"),
        ("0x10000:1:1", b"Connection serial must fit in 16 bits"),
        ("1:2", b"Enter connection number or"),
    ):
        invalid = subprocess.run(
            [exe, "connection-data", LOCAL, LOCAL, selector], capture_output=True, timeout=5, creationflags=NO_WINDOW,
        )
        assert invalid.returncode == 1 and error in invalid.stderr, invalid.stderr
    print("Connection data passed number and triad lookup, route, rejection, correlation, and malformed reply checks.")


def check_manager_info(exe, root):
    for case, mode, route, exit_code in (
        ("direct", "manager-info", None, 0),
        ("routed-optional", "manager-info-optional", "1/3", 0),
        ("malformed", "manager-info-malformed", None, 1),
        ("router-rejected", "manager-info", "1/7", 1),
    ):
        command = [exe, "manager-info", LOCAL, LOCAL, "1"]
        if route:
            command.extend(("--route", route))
        result, peer = with_adapter(root, f"manager-info-{case}", command, mode)
        assert result.returncode == exit_code and not result.stderr, (result.stdout, result.stderr)
        report = json.loads(result.stdout)
        (root / f"manager-info-{case}.json").write_text(result.stdout, encoding="utf-8")
        assert (report["class"], report["instance"], report.get("route")) == (6, 1, route)
        assert peer["registrations"] == 1 and peer["unregistered"] and not peer["forward_close"]
        assert peer["manager_attributes"] == list(range(1, 9))
        assert peer["route_hex"] == {None: "", "1/3": "0103", "1/7": "0107"}[route]
        rows = report["results"]
        assert [row["path"] for row in rows] == [
            {"class": 6, "instance": 1, "attribute": attr} for attr in range(1, 9)
        ]
        if case == "router-rejected":
            assert all(row["reply_from"] == "router" and row["extended_status"] == [0x0311] for row in rows)
            continue
        expected = ["65535", "0", "513", "32773", "42", "2", "3", "41248"]
        if case == "routed-optional":
            unsupported = rows[2]
            assert (unsupported["reply_from"], unsupported["general_status"], unsupported["extended_status"]) == (
                "target", 0x14, [0x0302],
            )
            expected[2] = None
        if case == "malformed":
            assert rows[4]["data_hex"] == "2A 00 01 00"
            assert "requires a two-byte UINT" in rows[4]["decode_error"]
            expected[4] = None
        assert [row.get("decoded") for row in rows] == expected
    result = subprocess.run([exe, "manager-info", LOCAL, LOCAL, "0"], capture_output=True, timeout=5)
    assert result.returncode != 0 and b"nonzero instance" in result.stderr
    print("Connection Manager counters passed direct, routed optional, malformed and router-rejected replies.")


def check_parameter_group_all(exe, root):
    for case, route, members, error, status in (
        ("direct", None, [7, 257, 7], None, None),
        ("routed", "1/3", [7, 257, 7], None, None),
        ("large", None, list(range(1, 301)), None, None),
        ("empty", None, [], None, None),
        ("bad-name", None, None, "name exceeds the reply length", None),
        ("no-count", None, None, "missing its member count", None),
        ("truncated", "1/3", None, "declares 3 members", None),
        ("trailing", None, None, "Reply has 7 bytes after the count", None),
        ("zero", None, None, "Member 2: Parameter instance must be nonzero", None),
        ("unsupported", "1/3", None, None, 0x08),
        ("too-large", None, None, None, 0x11),
    ):
        mode = "parameter-group-all" if case in ("direct", "routed") else f"parameter-group-all-{case}"
        command = [exe, "parameter-group", LOCAL, LOCAL, "1", "--all"]
        if route:
            command.extend(("--route", route))
        result, peer = with_adapter(root, f"group-all-{case}", command, mode, encoding="utf-8", timeout=30)
        assert result.returncode == int(members is None) and not result.stderr, (result.stdout, result.stderr)
        assert (peer["registrations"], peer["unregistered"], peer["forward_close"]) == (1, True, False)
        assert peer["route_hex"] == ("0103" if route else "")
        assert peer["parameter_group_all_requests"] == ["010220102401"]
        assert "parameter_group_attributes" not in peer
        report = json.loads(result.stdout)
        (root / f"group-all-{case}.json").write_text(result.stdout, encoding="utf-8")
        assert report["path"] == {"class": 16, "instance": 1, "attribute": None}
        assert report["route"] == route and report["service"] == "Get_Attributes_All"
        if members is not None:
            assert report["name"] == ("DriveA" if members else "")
            assert report["declared_members"] == len(members)
            assert [(row["slot"], row["parameter_instance"]) for row in report["members"]] == list(enumerate(members, 1))
        elif error:
            assert "members" not in report and "data_hex" in report
            assert error in report["decode_error"]
        else:
            assert "members" not in report and "data_hex" not in report
            assert report["general_status"] == status
            if route:
                assert report["reply_from"] == "target" and report["extended_status"] == [0x0302]
    print("Bulk Parameter Group reads passed single-request direct and routed exchanges, large and empty groups, and failure reports.")


def check_parameter_group(exe, root):
    for case, mode, after, route, count, members, next_after, exit_code in (
        ("direct", "parameter-group", 0, None, 3, [(1, 7), (2, 257), (3, 7)], None, 0),
        ("first", "parameter-group-long", 0, "1/3", 35, [(i, 100 + i) for i in range(1, 33)], 32, 0),
        ("second", "parameter-group-long", 32, "1/3", 35, [(33, 257), (34, 134), (35, 135)], None, 0),
        ("last-slot", "parameter-group-top", 65534, None, 65535, [(65535, 65535)], None, 0),
        ("empty", "parameter-group-empty", 0, None, 0, [], None, 0),
        ("stale", "parameter-group-empty", 2, None, 0, [], None, 1),
        ("malformed", "parameter-group-malformed", 0, None, 4, [(1, 7)], None, 1),
        ("bad-count", "parameter-group-bad-count", 0, None, None, [], None, 1),
    ):
        command = [exe, "parameter-group", LOCAL, LOCAL, "1"]
        if after:
            command.append(str(after))
        if route:
            command.extend(("--route", route))
        result, peer = with_adapter(root, f"group-{case}", command, mode, encoding="utf-8", timeout=30)
        assert result.returncode == exit_code and not result.stderr, (result.stdout, result.stderr)
        assert (peer["registrations"], peer["unregistered"], peer["forward_close"]) == (1, True, False)
        assert peer["route_hex"] == ("0103" if route else "")
        assert peer["parameter_group_attributes"] == [1, 2, *range(after + 3, min(count or 0, after + 32) + 3)]
        report = json.loads(result.stdout)
        (root / f"group-{case}.json").write_text(result.stdout, encoding="utf-8")
        assert (report["class"], report["instance"], report.get("route")) == (16, 1, route)
        assert (report["name"], report["declared_members"], report["after"]) == ("Setup", count, after)
        assert report["usable"] == (exit_code == 0) and report["next_after"] == next_after
        assert [(row["slot"], row["parameter_instance"]) for row in report["members"]] == members
        if case == "malformed":
            rows = {row["path"]["attribute"]: row for row in report["results"]}
            assert rows[4]["data_hex"] == "00 00" and "nonzero" in rows[4]["decode_error"]
            assert rows[5]["data_hex"] == "12" and "two-byte UINT" in rows[5]["decode_error"]
            assert rows[6]["general_status"] == 0x14
        if case == "bad-count":
            row = report["results"][1]
            assert row["data_hex"] == "03" and "two-byte UINT" in row["decode_error"]
    for args, error in ((["0"], b"nonzero instance"), (["1", "65536"], b"Member cursor")):
        invalid = subprocess.run([exe, "parameter-group", LOCAL, LOCAL, *args],
                                 capture_output=True, timeout=5, creationflags=NO_WINDOW)
        assert invalid.returncode == 1 and error in invalid.stderr
    print("Parameter groups passed ordered member discovery, routed paging, full-width slots, and malformed replies.")


def check_parameter_scaling(exe, root):
    for case, mode, route, exit_code in (
        ("direct", "parameter-info-scaling", None, 0),
        ("links", "parameter-info-scaling-links", "1/3", 0),
        ("unavailable", "parameter-info-scaling-unavailable", None, 0),
        ("malformed", "parameter-info-scaling-malformed", None, 1),
    ):
        instance = 1 if route else 257
        command = [exe, "parameter-info", LOCAL, LOCAL, str(instance), "--scaling"]
        if route:
            command.extend(("--route", route))
        result, peer = with_adapter(root, f"scaling-{case}", command, mode, encoding="utf-8", timeout=30)
        assert result.returncode == exit_code and not result.stderr, (result.stdout, result.stderr)
        assert (peer["registrations"], peer["unregistered"], peer["forward_close"]) == (1, True, False)
        assert peer["route_hex"] == ("0103" if route else "")
        assert peer["parameter_attributes"] == list(range(1, 22))
        report = json.loads(result.stdout)
        (root / f"scaling-{case}.json").write_text(result.stdout, encoding="utf-8")
        assert (report["class"], report["instance"], report.get("route")) == (15, instance, route)
        scaling = report["scaling"]
        rows = {row["path"]["attribute"]: row for row in report["results"]}
        assert rows[1]["decoded"] == "-42"
        if case == "unavailable":
            assert scaling["flags"] == {"scaling": False, "links": False, "extended_precision": False}
            assert all(value is None for key, value in scaling.items() if key != "flags")
            assert all(rows[attr]["general_status"] == 0x14 for attr in range(13, 22))
            continue
        assert scaling["flags"] == {"scaling": True, "links": bool(route), "extended_precision": bool(route)}
        assert (scaling["multiplier"], scaling["base"], scaling["offset_word"]) == (2, 1, 0xFFF6)
        assert (rows[16]["data_hex"], rows[16]["decoded"]) == ("F6 FF", "0xFFF6")
        assert scaling["multiplier_link"] == (300 if route else 0)
        assert rows[17]["decoded"] == ("Parameter 300" if route else "No linked parameter")
        assert scaling["offset_link"] == (511 if route else 0)
        assert scaling["divisor_link"] == 0
        if case == "malformed":
            assert scaling["divisor"] is None and scaling["decimal_precision"] is None and scaling["base_link"] is None
            assert rows[14]["data_hex"] == "64" and "two-byte word" in rows[14]["decode_error"]
            assert rows[21]["data_hex"] == "03 00" and "one-byte USINT" in rows[21]["decode_error"]
            assert rows[19]["general_status"] == 0x14
        else:
            assert (scaling["divisor"], scaling["decimal_precision"], scaling["base_link"]) == (100, 3, 0)
    print("Parameter scaling passed one-session coefficients, raw offsets, routed links and partial replies.")


def check_parameter_info(exe, root):
    for case, route, exit_code in (
        ("standard", None, 0),
        ("stub", "1/3", 0),
        ("encoded-type", None, 0),
        ("malformed", None, 1),
        ("wrong-type-width", None, 1),
        ("real", None, 0),
    ):
        instance = 1 if route else 257
        command = [exe, "parameter-info", LOCAL, LOCAL, str(instance)]
        if route:
            command.extend(("--route", route))
        mode = "parameter-info" if case == "standard" else f"parameter-info-{case}"
        result, peer = with_adapter(root, f"param-{case}", command, mode, encoding="utf-8")
        assert result.returncode == exit_code and not result.stderr, (result.stdout, result.stderr)
        assert peer["parameter_attributes"] == list(range(1, 13))
        assert (peer["registrations"], peer["unregistered"], peer["forward_close"]) == (1, True, False)
        assert peer["route_hex"] == ("0103" if route else "")
        report = json.loads(result.stdout)
        (root / f"param-{case}.json").write_text(result.stdout, encoding="utf-8")
        assert (report["class"], report["instance"], report.get("route")) == (15, instance, route)
        assert report["link_path_size_matches"] == (case != "malformed")
        assert "scaling" not in report
        rows = {row["path"]["attribute"]: row for row in report["results"]}
        assert rows[3]["data_hex"] == "20 04 24 64 30 03"
        assert rows[4]["decoded"] == "0x0010 · Read only"
        if case == "stub":
            assert rows[1]["decoded"] == "-42"
            assert all((rows[attr]["reply_from"], rows[attr]["general_status"], rows[attr]["extended_status"])
                       == ("target", 0x14, [0x0302]) for attr in range(7, 13))
        elif case == "encoded-type":
            assert rows[5]["decoded"] == "Encoded type C3 00"
            assert (rows[1]["data_hex"], rows[1]["decoded"]) == ("D6 FF", "2 bytes")
        elif case == "malformed":
            assert rows[7]["data_hex"] == "09 57 65 69 67 68 74" and "SHORT_STRING" in rows[7]["decode_error"]
            assert rows[10]["data_hex"] == "18 FC FF FF"
            assert "Declared size is 2 bytes" in rows[10]["decode_error"]
        elif case == "wrong-type-width":
            assert all("INT requires 2 bytes" in rows[attr]["decode_error"] for attr in (1, 10, 11, 12))
        else:
            assert [rows[attr]["decoded"] for attr in (7, 8, 9)] == ["Weight", "kg", "Example"]
            expected = ["10.5", "-0.25", "21.5", "5.125"] if case == "real" else ["-42", "-1000", "1000", "10"]
            assert [rows[attr]["decoded"] for attr in (1, 10, 11, 12)] == expected
    invalid = subprocess.run([exe, "parameter-info", LOCAL, LOCAL, "0"],
                             capture_output=True, timeout=5, creationflags=NO_WINDOW)
    assert invalid.returncode == 1 and b"nonzero instance" in invalid.stderr
    print("Parameter Object passed direct and routed inspection, optional fields, scalar and raw types, and malformed replies.")


def check_qos_info(exe, root):
    for case, mode, route, exit_code in (
        ("direct", "qos-info", None, 0),
        ("routed-optional", "qos-info-optional", "1/3", 0),
        ("malformed", "qos-info-malformed", None, 1),
    ):
        command = [exe, "qos-info", LOCAL, LOCAL, "1"]
        if route:
            command.extend(("--route", route))
        result, peer = with_adapter(root, f"qos-info-{case}", command, mode)
        assert result.returncode == exit_code and not result.stderr, (result.stdout, result.stderr)
        report = json.loads(result.stdout)
        (root / f"qos-info-{case}.json").write_text(result.stdout, encoding="utf-8")
        assert (report["class"], report["instance"], report.get("route")) == (0x48, 1, route)
        assert peer["registrations"] == 1 and peer["unregistered"] and not peer["forward_close"]
        assert peer["qos_attributes"] == list(range(1, 9))
        assert peer["route_hex"] == ("0103" if route else "")
        rows = report["results"]
        assert [row["path"] for row in rows] == [
            {"class": 0x48, "instance": 1, "attribute": attr} for attr in range(1, 9)
        ]
        expected = ["Enabled", "59", "47", "63", "46", "43", "0", "27"]
        if route:
            assert all(row["reply_from"] == "target" for row in rows)
            assert all((row["general_status"], row["extended_status"]) == (0x14, [0x0302]) for row in rows[:3])
            expected[:3] = [None] * 3
        if case == "malformed":
            for index, wire, message in (
                (0, "02", "requires 0 or 1"),
                (3, "40", "requires a value from 0 to 63"),
                (4, "2E 00", "one-byte USINT"),
            ):
                assert rows[index]["data_hex"] == wire and message in rows[index]["decode_error"]
                expected[index] = None
        assert [row.get("decoded") for row in rows] == expected
    result = subprocess.run([exe, "qos-info", LOCAL, LOCAL, "0"], capture_output=True, timeout=5)
    assert result.returncode != 0 and b"nonzero instance" in result.stderr
    print("QoS settings passed direct, routed optional, and malformed replies.")


def check_assembly_info(exe, root):
    for case, mode, route, exit_code, declared, data, match in (
        ("direct", "assembly-info", None, 0, 3, 3, True),
        ("routed-mismatch", "assembly-info", "1/3", 0, 32, 3, False),
        ("size-unsupported", "assembly-info-size-unsupported", None, 0, None, 3, None),
        ("data-unsupported", "assembly-info-data-unsupported", None, 0, 3, None, None),
        ("malformed", "assembly-info-malformed", None, 1, None, 3, None),
        ("empty", "assembly-info-empty", None, 0, 0, 0, True),
    ):
        command = [exe, "assembly-info", LOCAL, LOCAL, "101"]
        if route:
            command.extend(("--route", route))
        result, peer = with_adapter(root, f"assembly-info-{case}", command, mode)
        assert result.returncode == exit_code and not result.stderr, (result.stdout, result.stderr)
        report = json.loads(result.stdout)
        (root / f"assembly-info-{case}.json").write_text(result.stdout, encoding="utf-8")
        assert (report["class"], report["instance"], report.get("route")) == (4, 101, route)
        assert (report["declared_size_bytes"], report["data_size_bytes"], report["sizes_match"]) == (
            declared, data, match,
        )
        assert peer["registrations"] == 1 and peer["unregistered"] and not peer["forward_close"]
        assert peer["assembly_attributes"] == [4, 3] and peer["route_hex"] == ("0103" if route else "")
        size_reply, data_reply = report["results"]
        assert [row["path"] for row in report["results"]] == [
            {"class": 4, "instance": 101, "attribute": attr} for attr in (4, 3)
        ]
        if declared is not None:
            assert size_reply["decoded"] == f"{declared} bytes"
        if case == "malformed":
            assert size_reply["data_hex"] == "03" and "two-byte UINT" in size_reply["decode_error"]
        if case.endswith("unsupported"):
            reply = size_reply if case == "size-unsupported" else data_reply
            assert (reply["general_status"], reply["extended_status"]) == (0x14, [0x0302])
        if data is not None:
            assert data_reply["bytes"] == data and data_reply["decoded"] is None
            assert data_reply["data_hex"] == ("A5 16 2C" if data else "")
    result = subprocess.run([exe, "assembly-info", LOCAL, LOCAL, "0"], capture_output=True, timeout=5)
    assert result.returncode != 0 and b"nonzero instance" in result.stderr
    print("Assembly size and raw data passed direct, routed mismatch, optional, malformed, and empty replies.")


def check_profile_assemblies(exe, root):
    source = PROFILE.read_text(encoding="utf-8")
    routed = ('io_route = "1/3"\n'
              + source.replace("input_size = 4", "input_min_size = 3\ninput_size = 6")
              .replace("output_size = 0", "output_min_size = 1\noutput_size = 3")
              .replace("input_only = true", "input_only = false")
              .replace("config_size = 0", "config_size = 2")
              .replace("run_idle = false", "run_idle = true"))
    shared = (source.replace("output_instance = 254", "output_instance = 101")
              .replace("output_size = 0", "output_size = 4")
              .replace("input_only = true", "input_only = false")
              .replace("config_instance = 1\n", ""))
    config = (source.replace("input_only = true", "input_only = false")
              .replace("config_size = 0", "config_size = 2"))
    for name, profile, mode, route, instances, expected in (
        ("fixed", source, "profile-assemblies", None, [101, 254],
         [("Input", 101, 4, 4, 4, True), ("Output", 254, 0, 0, 0, True)]),
        ("variable-routed", routed, "profile-assemblies", "1/3", [101, 254, 1],
         [("Input", 101, 3, 6, 5, True), ("Output", 254, 1, 3, 4, False),
          ("Configuration", 1, 2, 2, None, None)]),
        ("shared", shared, "profile-assemblies", None, [101],
         [("Input", 101, 4, 4, 4, True), ("Output", 101, 4, 4, 4, True)]),
        ("malformed", config, "profile-assemblies-malformed", None, [101, 254, 1],
         [("Input", 101, 4, 4, 4, True), ("Output", 254, 0, 0, 0, True),
          ("Configuration", 1, 2, 2, None, None)]),
    ):
        case = f"profile-assemblies-{name}"
        path = root / f"{case}.toml"
        path.write_text(profile, encoding="utf-8")
        result, peer = with_adapter(root, case, [exe, "check-assemblies", path], mode)
        complete = all(check[-1] is True for check in expected)
        assert result.returncode == (0 if complete else 1) and not result.stderr, (result.stdout, result.stderr)
        report = json.loads(result.stdout)
        (root / f"{case}.json").write_text(result.stdout, encoding="utf-8")
        assert report["matches_profile"] is complete and report.get("route") == route
        keys = ("role", "instance", "minimum_bytes", "maximum_bytes", "declared_size_bytes", "matches_profile")
        assert [tuple(row[key] for key in keys) for row in report["checks"]] == expected
        assert peer["registrations"] == 1 and peer["unregistered"] and not peer["forward_close"]
        assert peer["assembly_size_instances"] == instances and peer["route_hex"] == ("0103" if route else "")
        assert [row["path"] for row in report["results"]] == [
            {"class": 4, "instance": instance, "attribute": 4} for instance in instances
        ]
        last = report["results"][-1]
        if route:
            assert last["reply_from"] == "target" and last["extended_status"] == [0x0302]
        if name == "malformed":
            assert last["data_hex"] == "00" and "two-byte UINT" in last["decode_error"]
    invalid = root / "profile-assemblies-invalid.toml"
    invalid.write_text(source.replace("input_instance = 101", "input_instance = 0"), encoding="utf-8")
    result = subprocess.run([exe, "check-assemblies", invalid], capture_output=True, timeout=5)
    assert result.returncode == 1 and b"instance must be nonzero" in result.stderr
    print("Profile assembly sizes passed direct, routed ranges, shared instances, and malformed size checks.")


def check_list_services(exe, root):
    adapter = "127.0.0.2"
    for mode, error in (
        ("list-services", None),
        ("list-services-tcp", None),
        ("list-services-malformed", "Invalid ListServices item list"),
        ("list-services-rejected", "EIP encapsulation status 0x00000001"),
        ("list-services-header", "Invalid ListServices encapsulation reply"),
        ("list-services-stream", None),
        ("list-services-stream-context", "ListServices reply sender context does not match"),
        ("list-services-stream-truncated", "EtherNet/IP reply ended early"),
    ):
        tcp = mode.startswith("list-services-stream")
        command = [exe, "list-services", adapter, LOCAL]
        if tcp:
            command.append("--tcp")
        result, peer = with_adapter(
            root, mode, command, mode, fixture_args=("--address", adapter),
        )
        request = bytes.fromhex(peer["request_hex"])
        assert len(request) == 24 and request[:12] == bytes.fromhex("04 00 00 00 00 00 00 00 00 00 00 00")
        assert request[20:] == bytes(4) and peer["source_ip"] == LOCAL
        if tcp:
            assert peer["tcp_eof"]
        if error is not None:
            assert result.returncode == 1 and not result.stdout and error in result.stderr
            (root / f"{mode}.txt").write_text(result.stderr, encoding="utf-8")
            continue
        assert result.returncode == 0 and not result.stderr, (result.stdout, result.stderr)
        (root / f"{mode}.json").write_text(result.stdout, encoding="utf-8")
        report = json.loads(result.stdout)
        assert (report["adapter_ip"], report["local_ip"]) == (adapter, LOCAL)
        assert report["transport"] == ("tcp" if tcp else "udp")
        communications, unknown = report["services"]
        both = mode != "list-services-tcp"
        assert communications["type_id"] == 0x0100 and len(bytes.fromhex(communications["data_hex"])) == 20
        assert communications["communications"] == {
            "name": "Communications", "protocol_version": 1,
            "capability_flags": 0x8120 if both else 0x0020,
            "cip_over_tcp": True, "cyclic_io_over_udp": both,
        }
        assert unknown == {"type_id": 0x9001, "data_hex": "A5 16 2C"}
    invalid = subprocess.run([exe, "list-services", "255.255.255.255", LOCAL], capture_output=True, timeout=5)
    assert invalid.returncode == 1 and b"Enter unicast" in invalid.stderr
    print("ListServices passed UDP and fragmented TCP replies, context checks, and malformed or rejected replies.")


def check_object_list(exe, root):
    for case, mode, route, expected, error in (
        ("direct", "object-list", None, [0x1234, 4, 0xF6, 6], None),
        ("routed", "object-list", "1/3", [0x1234, 4, 0xF6, 6], None),
        ("empty", "object-list-empty", None, [], None),
        ("unsupported", "object-list-unsupported", None, None, None),
        ("router-rejected", "object-list", "1/7", None, None),
        ("malformed", "object-list-malformed", None, None, "Object List declares 4 IDs"),
        ("invalid-id", "object-list-zero", None, None, "Object List contains class ID zero"),
    ):
        command = [exe, "list-objects", LOCAL, LOCAL]
        if route:
            command.extend(("--route", route))
        result, peer = with_adapter(root, f"object-list-{case}", command, mode)
        assert result.returncode == (0 if expected is not None else 1) and not result.stderr
        report = json.loads(result.stdout)
        (root / f"object-list-{case}.json").write_text(result.stdout, encoding="utf-8")
        assert (report["class"], report["instance"], report.get("route"), report["class_ids"]) == (
            2, 1, route, expected,
        )
        assert peer["registrations"] == 1 and peer["unregistered"] and not peer["forward_close"]
        assert peer["object_list_requests"] == ["0e03200224013001"]
        assert peer["route_hex"] == {None: "", "1/3": "0103", "1/7": "0107"}[route]
        row, = report["results"]
        assert row["path"] == {"class": 2, "instance": 1, "attribute": 1}
        if expected is not None:
            assert row["decoded"] == "[" + ", ".join(f"0x{id:04X}" for id in expected) + "]"
        if error:
            assert error in row["decode_error"]
            assert row["data_hex"] == ("04 00 34 12 04 00" if case == "malformed" else "02 00 34 12 00 00")
        if case == "unsupported":
            assert (row.get("reply_from", "target"), row["general_status"], row["extended_status"]) == (
                "target", 0x14, [0x0302],
            )
        if case == "router-rejected":
            assert (row["reply_from"], row["general_status"], row["extended_status"]) == ("router", 1, [0x0311])
    print("Object List passed direct, routed, empty, unsupported, and malformed replies.")


def check_instance_list(exe, root):
    for case, mode, route, after, ids, next_after, error in (
        ("first", "instance-list", None, None, [1, 44, 300], 300, None),
        ("routed-tail", "instance-list", "1/3", "0x12C", [600], None, None),
        ("empty", "instance-list", None, "600", [], None, None),
        ("unsupported", "instance-list-unsupported", None, None, None, None, None),
        ("router-rejected", "instance-list", "1/7", None, None, None, None),
        ("malformed", "instance-list-malformed", None, None, None, None, "declares 2 IDs"),
        ("stalled", "instance-list-stalled", "1/3", "300", None, None, "must increase beyond"),
    ):
        command = [exe, "list-instances", LOCAL, LOCAL, "0x1234"]
        if after is not None:
            command.append(after)
        if route:
            command.extend(("--route", route))
        result, peer = with_adapter(root, f"instance-list-{case}", command, mode)
        assert result.returncode == (0 if ids is not None else 1) and not result.stderr
        report = json.loads(result.stdout)
        (root / f"instance-list-{case}.json").write_text(result.stdout, encoding="utf-8")
        assert report["service"] == "Find_Next_Object_Instance" and report["requested_max"] == 64
        cursor = int(after, 0) if after else 0
        assert report["path"] == {"class": 0x1234, "instance": cursor, "attribute": None}
        assert (report.get("route"), report["instance_ids"], report["next_after"]) == (route, ids, next_after)
        assert peer["registrations"] == 1 and peer["unregistered"] and not peer["forward_close"]
        assert peer["instance_list_cursors"] == [cursor]
        assert peer["route_hex"] == {None: "", "1/3": "0103", "1/7": "0107"}[route]
        if error:
            assert error in report["decode_error"] and len(bytes.fromhex(report["data_hex"])) == 3
        if case == "unsupported":
            assert report["general_status"] == 0x08
        if case == "router-rejected":
            assert (report["reply_from"], report["extended_status"]) == ("router", [0x0311])
    invalid = subprocess.run([exe, "list-instances", LOCAL, LOCAL, "4", "65536"], capture_output=True, timeout=5)
    assert invalid.returncode == 1 and b"cursor must be from 0 to 65535" in invalid.stderr
    print("Instance browsing passed sparse, routed, terminal, unsupported, and malformed replies.")


def check_attribute_list(exe, root):
    command = [exe, "read-attribute-list", LOCAL, LOCAL, "0x01", "1"]
    for case, mode, route, status in (
        ("attribute-list", "attribute-list", None, 0),
        ("attribute-list-routed", "attribute-list-mixed", "1/3", 0x0A),
        ("attribute-list-malformed", "attribute-list-malformed", None, 0),
        ("attribute-list-unsupported", "attribute-list-unsupported", None, 0x08),
        ("attribute-list-router-error", "attribute-list", "1/7", 1),
    ):
        args = [*command, "1:2", "0x100:1", "6:4", *(("--route", route) if route else ())]
        result, peer = with_adapter(root, case, args, mode)
        (root / f"{case}.json").write_text(result.stdout, encoding="utf-8")
        assert result.returncode == (case != "attribute-list") and not result.stderr
        assert peer["attribute_list_requests"] == ["0302200124010300010000010600"]
        assert peer["attribute_list_route"] == {"1/3": "0103", "1/7": "0107", None: ""}[route]
        assert peer["registrations"] == 1 and peer["unregistered"]
        report = json.loads(result.stdout)
        assert report["service"] == "Get_Attribute_List" and report["general_status"] == status
        assert report["complete"] == (case == "attribute-list")
        assert report["path"] == {"class": 1, "instance": 1, "attribute": None}
        assert report["requested_attributes"] == [
            {"attribute": 1, "bytes": 2}, {"attribute": 0x100, "bytes": 1}, {"attribute": 6, "bytes": 4},
        ]
        if case in ("attribute-list", "attribute-list-routed"):
            first, middle, last = report["results"]
            assert (first["data_hex"], first["decoded"]) == ("7B 00", "123")
            assert (last["data_hex"], last["decoded"]) == ("78 56 34 12", "0x12345678")
            assert [entry["attribute"] for entry in report["results"]] == [1, 0x100, 6]
            assert (middle["status"], middle["data_hex"]) == ((0x14, None) if route else (0, "C5"))
        else:
            assert "results" not in report
        if case == "attribute-list-malformed":
            assert report["data_hex"].endswith("FF")
            assert report["decode_error"] == "1 unexpected bytes after the attribute list"
        if case == "attribute-list-router-error":
            assert (report["reply_from"], report["extended_status"]) == ("router", [0x0311])
        else:
            assert report["reply_from"] == "target"
    for specs, error in (
        ([], b"Enter from 1 to 64 attributes"),
        (["1:2", "0x01:2"], b"Attribute IDs must be nonzero and unique"),
        (["1:65535"], b"Declared reply exceeds"),
    ):
        invalid = subprocess.run([*command, *specs], capture_output=True, timeout=5, creationflags=NO_WINDOW)
        assert invalid.returncode == 1 and error in invalid.stderr
    print("Get_Attribute_List passed direct, routed mixed-status, malformed, unsupported, and router rejection checks.")



def check_split_packets(exe, root, source):
    route = "1/2/2/192.0.2.100/1/0"
    packet_flag = "--multiple-service-packet"

    def run_case(label, route_path, mode, attribute, hint, group_sizes, *,
                 rejected=False, connected=False, packet_limit=None):
        shared_route = f'route = "{route_path}"\n' if route_path else ""
        expected_bytes = f"reply_bytes = {hint}\n" if hint is not None else ""
        profile = root / f"{label}.toml"
        names = [f"Field {index}" for index in range(sum(group_sizes))]
        uses_embedded_rejection = label == "split-class3-mixed"
        missing_reply = mode.endswith("-second-eof")
        preferences = f"\n[app]\ncip_unconnected_packet_limit = {packet_limit}\n" if packet_limit else ""
        profile.write_text(source + preferences + "".join(
            f'\n[[app.cip_reads]]\nname = "{name}"\n{shared_route}{expected_bytes}'
            f'path = {{ class = 1, instance = 1, attribute = {127 if uses_embedded_rejection and index == 1 else attribute} }}\n'
            for index, name in enumerate(names)
        ), encoding="utf-8")
        flags = [packet_flag, "--connected"] if connected else [packet_flag]
        if missing_reply:
            flags.append("--split-on-size-rejection")
        command = [exe, "read-saved-all", profile, *flags]
        preflight = subprocess.run([*command, "--plan"], capture_output=True, text=True,
                                   timeout=4, creationflags=NO_WINDOW, check=True)
        plan = json.loads(preflight.stdout)
        assert plan["mode"] == ("connected_packet" if connected else "packet")
        assert plan["route"] == route_path and plan["class3_size"] == (504 if connected else None)
        limit = 502 if connected else packet_limit or 504
        route_bytes = 30 if route_path and not connected else 0
        assert plan["request_limit_bytes"] == plan["reply_limit_bytes"] == limit
        assert plan["route_request_overhead_bytes"] == route_bytes
        assert [p["read_count"] for p in plan["packets"]] == group_sizes
        start = 1
        for packet, count in zip(plan["packets"], group_sizes, strict=True):
            assert packet == {
                "first_read": start, "read_count": count,
                "request_bytes": 8 + route_bytes + count * 10,
                "estimated_reply_bytes": 6 + count * (6 + (hint or 0)),
                "replies_without_size": count if hint is None else 0,
            }
            start += count
        result, peer = with_adapter(root, label, command, mode)
        assert result.returncode == int(rejected or uses_embedded_rejection), (result.stdout, result.stderr)
        document = json.loads(result.stdout)
        assert document.get("unconnected_packet_limit") == (None if connected else packet_limit)
        rows = document["results"]
        assert [item["name"] for item in rows] == (names[:group_sizes[0]] if rejected else names)
        statuses = ["success"] * len(rows)
        if uses_embedded_rejection:
            statuses[1] = "cip_rejected"
            assert rows[1]["extended_status"] == [0x0302]
        assert [item["status"] for item in rows] == statuses
        assert peer["registrations"] == 1 and peer.get("unregistered", False) == (not missing_reply)
        assert peer["forward_close"] == connected
        if connected:
            assert document["forward_close"] == {"outcome": "confirmed"}
            assert document["connection_route"] == route_path
        if rejected:
            assert document["failed_packet"] == {
                "first_read": group_sizes[0] + 1, "read_count": group_sizes[1],
                "reply_from": "exchange" if missing_reply else "router" if route_path and not connected else "target",
            }
            if missing_reply:
                assert document["packet_error"]["error"]
            else:
                assert document["packet_error"] == (
                    {"general_status": 1, "extended_status": [0x0311]} if route_path and not connected
                    else {"general_status": 0x1A, "extended_status": [0x0126]}
                )
        else:
            assert "failed_packet" not in document and "packet_error" not in document
        packets = peer["connected_requests" if connected else "explicit_requests"]
        assert len(packets) == (2 if rejected else len(group_sizes))
        observed_replies = ([size - 2 for size in peer["connected_reply_sizes"]] if connected
                            else peer["explicit_reply_sizes"])
        if missing_reply:
            observed_replies.append(None)
        assert len(observed_replies) == len(packets)
        assert document["packet_exchanges"] == [
            {**estimate, "reply_bytes": reply_bytes, "decoded": not rejected or index == 0}
            for index, (estimate, reply_bytes) in enumerate(zip(plan["packets"], observed_replies))
        ]
        for hex_packet, estimate in zip(packets, plan["packets"]):
            packet = bytes.fromhex(hex_packet)
            count = estimate["read_count"]
            assert len(packet) == estimate["request_bytes"] <= limit
            if route_path and not connected:
                assert packet[0] == 0x52
                size, = struct.unpack_from("<H", packet, 8)
                assert packet[12 + size:] == bytes.fromhex("0102120b3139322e302e322e313030000100")
                packet = packet[10:10 + size]
            assert packet[0] == 0x0A and struct.unpack_from("<H", packet, 6)[0] == count

    run_case("split-direct-request", None, "multiple-service", 6, None, [49, 15])
    run_case("split-routed-request", route, "multiple-service", 6, None, [46, 18])
    run_case("split-class3-request", route, "class3-routed-packet", 6, None, [49, 15], connected=True)
    run_case("split-class3-mixed", route, "class3-routed-packet", 7, 23, [17, 17, 16], connected=True)
    run_case("split-direct-failure", None, "multiple-service-second-reject", 7, 23, [17, 17, 16], rejected=True)
    run_case("split-router-failure", route, "multiple-service-second-reject", 7, 23, [17, 17, 16], rejected=True)
    run_case("split-forced-eof", None, "multiple-service-second-eof", 7, 23, [17, 17, 16], rejected=True)
    run_case("split-class3-failure", route, "class3-routed-packet-second-reject", 7, 23,
             [17, 17, 16], rejected=True, connected=True)

    run_case("custom-direct-reply-budget", None, "multiple-service", 7, 23, [3, 3, 1],
             packet_limit=96)
    run_case("custom-routed-request-budget", route, "multiple-service", 6, None, [4, 4, 3],
             packet_limit=84)
    run_case("custom-routed-larger-budget", route, "multiple-service", 6, None, [64],
             packet_limit=700)
    run_case("custom-class3-ignores-budget", route, "class3-routed-packet", 6, None, [49, 15],
             connected=True, packet_limit=96)

    long_route = root / "long-route-budget.toml"
    read = ('\n[[app.cip_reads]]\nname = "Field"\n'
            f'route = "{MAX_WORD_ROUTE}"\npath = {{ class = 1, instance = 1, attribute = 6 }}\n')
    long_route.write_text(source + read, encoding="utf-8")
    command = [exe, "read-saved-all", long_route, packet_flag, "--plan"]
    failed = subprocess.run(command, capture_output=True, text=True, timeout=4, creationflags=NO_WINDOW)
    assert failed.returncode == 1 and "needs 540 CIP request bytes" in failed.stderr
    long_route.write_text(source + "\n[app]\ncip_unconnected_packet_limit = 540\n" + read, encoding="utf-8")
    result = subprocess.run(command, capture_output=True, text=True, timeout=4, creationflags=NO_WINDOW, check=True)
    plan = json.loads(result.stdout)
    [packet] = plan["packets"]
    assert (plan["request_limit_bytes"], plan["route_request_overhead_bytes"], packet["request_bytes"]) == (540, 522, 540)
    shortest = '\n[[app.cip_reads]]\nname = "Identity object"\npath = { class = 1, instance = 1 }\n'
    for valid in (16, 65495):
        long_route.write_text(source + f"\n[app]\ncip_unconnected_packet_limit = {valid}\n" + shortest,
                              encoding="utf-8")
        result = subprocess.run(command, capture_output=True, text=True, timeout=4, creationflags=NO_WINDOW, check=True)
        plan = json.loads(result.stdout)
        assert plan["request_limit_bytes"] == valid and plan["packets"][0]["request_bytes"] == 16
    for invalid in (15, 65496):
        long_route.write_text(source + f"\n[app]\ncip_unconnected_packet_limit = {invalid}\n" + read, encoding="utf-8")
        result = subprocess.run(command, capture_output=True, text=True, timeout=4, creationflags=NO_WINDOW)
        assert result.returncode == 1 and "Unconnected CIP packet limit must be" in result.stderr

    oversized = root / "single-packet-reply-too-large.toml"
    oversized.write_text(source + '\n[[app.cip_reads]]\nname = "Oversized hint"\nreply_bytes = 491\n'
                         'path = { class = 1, instance = 1, attribute = 7 }\n', encoding="utf-8")
    result = subprocess.run([exe, "read-saved-all", oversized, packet_flag, "--connected"],
                            capture_output=True, text=True, timeout=4, creationflags=NO_WINDOW)
    assert result.returncode == 1 and not result.stdout
    assert "503 estimated CIP reply bytes" in result.stderr and "limit is 502 bytes" in result.stderr
    bad_plan = subprocess.run([exe, "read-saved-all", oversized, packet_flag, "--connected", "--plan"],
                              capture_output=True, text=True, timeout=4, creationflags=NO_WINDOW)
    assert bad_plan.returncode == 1 and not bad_plan.stdout and bad_plan.stderr == result.stderr
    sequential_plan = subprocess.run([exe, "read-saved-all", oversized, "--plan"],
                                     capture_output=True, text=True, timeout=4, creationflags=NO_WINDOW)
    assert sequential_plan.returncode == 1 and "--plan requires --multiple-service-packet" in sequential_plan.stderr
    print("Offline plans and packet reports matched direct, routed and Class 3 CIP request and reply sizes.")


def check_size_rejection_splits(exe, root, source):
    route = "1/2/2/192.0.2.100/1/0"
    packet_flag = "--multiple-service-packet"
    split_flag = "--split-on-size-rejection"

    def run_case(name, mode, *, via=None, connected=False, opt_in=None, count=7):
        profile = root / f"{name}.toml"
        shared_route = f'route = "{via}"\n' if via else ""
        preference = "\n[app]\ncip_split_on_size_rejection = true\n" if opt_in == "profile" else ""
        profile.write_text(source + preference + "".join(
            f'\n[[app.cip_reads]]\nname = "Read {index}"\n{shared_route}'
            'path = { class = 1, instance = 1, attribute = 6 }\n'
            for index in range(1, count + 1)
        ), encoding="utf-8")
        flags = [packet_flag]
        if connected:
            flags.append("--connected")
        if opt_in == "flag":
            flags.append(split_flag)
        result, peer = with_adapter(root, name, [exe, "read-saved-all", profile, *flags], mode)
        assert peer["registrations"] == 1 and peer["unregistered"]
        assert peer["forward_close"] == connected
        return result, peer

    expected_attempts = [(1, 7), (1, 3), (1, 1), (2, 2), (4, 4), (4, 2), (6, 2)]
    for name, mode, via, connected, opt_in, status, side in (
        ("adaptive-direct", "multiple-service-split-direct", None, False, "flag", 0x1A, "target"),
        ("adaptive-router", "multiple-service-split-router", route, False, "profile", 0x1B, "router"),
        ("adaptive-class3", "class3-routed-packet-split", route, True, "flag", 0x1B, "target"),
    ):
        result, peer = run_case(name, mode, via=via, connected=connected, opt_in=opt_in)
        assert result.returncode == 0, (result.stdout, result.stderr)
        report = json.loads(result.stdout)
        assert "packet_error" not in report and "failed_packet" not in report
        assert [read["name"] for read in report["results"]] == [f"Read {i}" for i in range(1, 8)]
        assert all(read["status"] == "success" for read in report["results"])
        assert report.get("forward_close") == ({"outcome": "confirmed"} if connected else None)
        attempts = report["packet_exchanges"]
        assert [(p["first_read"], p["read_count"]) for p in attempts] == expected_attempts
        requests = peer["connected_requests" if connected else "explicit_requests"]
        assert [p["request_bytes"] for p in attempts] == [len(bytes.fromhex(p)) for p in requests]
        for packet in attempts:
            if packet["read_count"] > 2:
                assert not packet["decoded"] and packet["reply_bytes"] == 6
                assert packet["split_rejection"] == {
                    "general_status": status, "extended_status": [0x0126], "reply_from": side,
                }
            else:
                assert packet["decoded"] and "split_rejection" not in packet

    result, peer = run_case("adaptive-disabled", "multiple-service-split-direct")
    assert result.returncode == 1 and not result.stdout and "0x1A" in result.stderr
    assert len(peer["explicit_requests"]) == 1

    result, peer = run_case("adaptive-single-too-large", "multiple-service-split-single-too-large",
                            opt_in="flag", count=3)
    report = json.loads(result.stdout)
    assert result.returncode == 1 and report["results"] == []
    assert report["failed_packet"] == {"first_read": 1, "read_count": 1, "reply_from": "target"}
    assert report["packet_error"] == {"general_status": 0x1A, "extended_status": [0x0126]}
    assert len(peer["explicit_requests"]) == 2
    assert [p["read_count"] for p in report["packet_exchanges"]] == [3, 1]
    assert report["packet_exchanges"][0]["split_rejection"]["general_status"] == 0x1A
    assert "split_rejection" not in report["packet_exchanges"][1]

    result, peer = run_case("adaptive-other-error", "class3-routed-packet-unsupported",
                            via=route, connected=True, opt_in="flag")
    report = json.loads(result.stdout)
    assert result.returncode == 1 and report["packet_error"]["general_status"] == 8
    assert len(peer["connected_requests"]) == 1 and "split_rejection" not in report["packet_exchanges"][0]
    result, peer = run_case("adaptive-malformed", "multiple-service-split-malformed", opt_in="flag")
    assert result.returncode == 1 and not result.stdout and "CIP" in result.stderr
    assert len(peer["explicit_requests"]) == 1
    print("Size-rejection recovery preserved read order, CIP rejections, size measurements and Class 3 close.")


def check_directional_class3_sizes(exe, root, source):
    route = "1/2/2/192.0.2.100/1/0"
    flags = ("--connected", "--multiple-service-packet")
    for mode, request, reply, via, attribute, hint, groups in (
        ("class3-asymmetric-standard-packet", 80, 256, None, 6, 4, [7, 4]),
        ("class3-routed-large-reply-packet", 96, 800, route, 7, 23, [8, 4]),
        ("class3-large-request-packet", 800, 96, None, 7, 17, [3, 3, 1]),
    ):
        profile = root / f"{mode}.toml"
        via_field = f'route = "{via}"\n' if via else ""
        preferences = f"\n[app]\ncip_class3_size = {request}\ncip_class3_reply_size = {reply}\n"
        profile.write_text(source + preferences + "".join(
            f'\n[[app.cip_reads]]\nname = "Read {i}"\n{via_field}reply_bytes = {hint}\n'
            f'path = {{ class = 1, instance = 1, attribute = {attribute} }}\n'
            for i in range(sum(groups))
        ), encoding="utf-8")
        command = [exe, "read-saved-all", profile, *flags]
        preview = subprocess.run([*command, "--plan"], capture_output=True, text=True,
                                 timeout=4, creationflags=NO_WINDOW, check=True)
        plan = json.loads(preview.stdout)
        assert (plan["class3_size"], plan["class3_reply_size"]) == (request, reply)
        assert (plan["request_limit_bytes"], plan["reply_limit_bytes"]) == (request - 2, reply - 2)
        assert [packet["read_count"] for packet in plan["packets"]] == groups
        result, peer = with_adapter(root, mode, command, mode)
        assert result.returncode == 0, (result.stdout, result.stderr)
        report = json.loads(result.stdout)
        assert (report["class3_size"], report["class3_reply_size"]) == (request, reply)
        assert report["large_forward_open"] == (max(request, reply) > 511)
        assert report["forward_close"] == {"outcome": "confirmed"}
        assert (peer["class3_size"], peer["class3_reply_size"]) == (request, reply)
        assert peer["open_service"] == (0x5B if max(request, reply) > 511 else 0x54)
        assert peer["registrations"] == 1 and peer["unregistered"]
        if via:
            assert peer["open_path_hex"] == peer["close_path_hex"] == "0102120b3139322e302e322e31303000010020022401"
        assert [row["name"] for row in report["results"]] == [f"Read {i}" for i in range(sum(groups))]
        assert report["packet_exchanges"] == [
            {**packet, "reply_bytes": connected_bytes - 2, "decoded": True}
            for packet, connected_bytes in zip(plan["packets"], peer["connected_reply_sizes"], strict=True)
        ]
        if mode == "class3-routed-large-reply-packet":
            assert max(peer["connected_reply_sizes"]) > request

    profile = root / "class3-reply-over-limit.toml"
    profile.write_text(source + '\n[app]\ncip_class3_size = 96\ncip_class3_reply_size = 32\n'
                       '\n[[app.cip_reads]]\nname = "Serial"\npath = {class = 1, instance = 1, attribute = 6}\n'
                       '\n[[app.cip_reads]]\nname = "Identity"\npath = {class = 1, instance = 1}\n'
                       '\n[[app.cip_reads]]\nname = "Unsent"\npath = {class = 1, instance = 1, attribute = 1}\n',
                       encoding="utf-8")
    result, peer = with_adapter(root, "class3-reply-over-limit",
                                [exe, "read-saved-all", profile, "--connected"],
                                "class3-asymmetric-reply-over-limit")
    report = json.loads(result.stdout)
    assert result.returncode == 1 and [row["status"] for row in report["results"]] == [
        "success", "exchange_failed", "not_attempted",
    ]
    assert "beyond the requested 32 bytes" in report["results"][1]["error"]
    assert report["forward_close"] == {"outcome": "confirmed"} and peer["open_service"] == 0x54
    assert len(peer["connected_requests"]) == 2 and peer["connected_reply_sizes"][1] > 32
    print("Directional Class 3 sizes verified on standard, Large, routed, and oversized-reply fixtures.")

def check_class3_open_size_rejections(exe, root, source):
    for mode, route, request, reply, code, detail, maximum in (
        ("class3-routed-large-size-reply-open-reject", "1/3", 96, 800, 0x0128,
         "T->O size rejected (800 wire bytes requested)", "maximum of 504 wire bytes"),
        ("class3-size-request-open-reject", None, 80, 256, 0x0127,
         "O->T size rejected (80 wire bytes requested)", None),
    ):
        profile = root / f"{mode}.toml"
        route_field = f'route = "{route}"\n' if route else ""
        profile.write_text(
            source + f"\n[app]\ncip_class3_size = {request}\ncip_class3_reply_size = {reply}\n"
            '\n[[app.cip_reads]]\nname = "Serial"\n'
            + route_field + 'path = { class = 1, instance = 1, attribute = 6 }\n',
            encoding="utf-8",
        )
        result, peer = with_adapter(root, mode, [exe, "read-saved-all", profile, "--connected"], mode)
        assert result.returncode == 1 and not result.stdout
        assert f"0x{code:04X}" in result.stderr and detail in result.stderr, result.stderr
        if maximum is None:
            assert "maximum of" not in result.stderr
        else:
            assert maximum in result.stderr and "0x01F8" in result.stderr
            assert f"Large Forward_Open via {route}" in result.stderr
        assert peer["open_service"] == (0x5B if max(request, reply) > 511 else 0x54)
        assert (peer["class3_size"], peer["class3_reply_size"]) == (request, reply)
        assert peer["registrations"] == 1 and peer["unregistered"]
        assert "connected_requests" not in peer and not peer["forward_close"]
    print("Class 3 open rejections reported the correct direction and optional peer limit.")


def check_class3_open_rpi_rejection(exe, root, source):
    profile = root / "class3-routed-rpi-open-reject.toml"
    profile.write_text(
        source + '\n[app]\n[[app.cip_reads]]\nname = "Serial"\nroute = "1/3"\n'
        'path = { class = 1, instance = 1, attribute = 6 }\n',
        encoding="utf-8",
    )
    result, peer = with_adapter(root, "class3-routed-rpi-open-reject",
                                [exe, "read-saved-all", profile, "--connected"],
                                "class3-routed-rpi-open-reject", encoding="utf-8")
    assert result.returncode == 1 and not result.stdout
    assert "Class 3 Forward_Open via 1/3" in result.stderr and "0x0112" in result.stderr
    assert "requested RPI O->T 2000000 µs, T->O 2000000 µs" in result.stderr
    assert "O->T requested interval acceptable, T->O maximum 1500000 µs" in result.stderr
    assert "1234 µs" not in result.stderr
    assert peer["registrations"] == 1 and peer["unregistered"]
    assert "connected_requests" not in peer and not peer["forward_close"]
    print("Routed Class 3 exposed RPI rejection advice before any connected reads.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("results", type=Path)
    args = parser.parse_args()
    exe, root = args.exe.resolve(strict=True), args.results.resolve()
    root.mkdir(parents=True, exist_ok=False)
    (root / "discovery.json").write_text(json.dumps(discover(exe), indent=2), encoding="utf-8")
    check_identity_discovery_tcp(exe, root)

    eds = root / "utf16.eds"
    eds.write_text(
        PROFILE.with_suffix(".eds").read_text(encoding="utf-8")
        .replace("Param1,,Assem101", "Param1,600,Assem101")
        .replace("20 04 24 01 2C FE 2C 65", "34 04 01 00 0C 00 01 00 01 00 21 00 04 00 24 01 2C FE 2C 65"),
        encoding="utf-16",
    )
    imported = subprocess.run([exe, "eds", eds], capture_output=True, text=True,
                              timeout=5, creationflags=NO_WINDOW, check=True)
    eds_report = tomllib.loads(imported.stdout)
    assert eds_report["device"] == {
        "vendor": 0, "device_type": 12, "product_code": 1,
        "major": 1, "minor": 0, "product_name": "Loopback Adapter",
    }
    eds_profile, = eds_report["profiles"]
    assert eds_profile["supported"] and eds_profile["fields"]["Electronic key"] == "1:12:1 1.0"
    assert eds_profile["fields"]["Large Forward_Open"] == "Required by imported connection size"
    assert "input_layout" not in eds_profile

    compatible_eds = root / "compatible-key.eds"
    compatible_eds.write_text(eds.read_text(encoding="utf-16").replace(
        "34 04 01 00 0C 00 01 00 01 00", "34 04 01 00 0C 00 01 00 81 01"), encoding="utf-16")
    imported = subprocess.run([exe, "eds", compatible_eds], capture_output=True, text=True,
                              timeout=5, creationflags=NO_WINDOW, check=True)
    [compatible] = tomllib.loads(imported.stdout)["profiles"]
    assert compatible["supported"] and compatible["fields"]["Electronic key"] == "1:12:1 1.1 (compatible mode)"
    compatible_profile = root / "compatible-key.toml"
    profile_text = PROFILE.read_text(encoding="utf-8") + (
        '\n[electronic_key]\nvendor = 1\ndevice_type = 12\nproduct = 1\nmajor = 1\nminor = 1\ncompatible = true\n')
    compatible_profile.write_text(profile_text, encoding="utf-8")
    result = subprocess.run([exe, "validate", compatible_profile, compatible_eds, "Connection1"],
                            capture_output=True, text=True, timeout=5, creationflags=NO_WINDOW, check=True)
    checked = tomllib.loads(result.stdout)
    assert checked["electronic_key"] == {
        "vendor": 1, "device_type": 12, "product": 1, "major": 1, "minor": 1, "compatible": True,
    }
    assert next(item for item in checked["origins"] if item["field"] == "Electronic key")["state"] == "eds"
    invalid_key = root / "invalid-compatible-key.toml"
    invalid_key.write_text(profile_text.replace("minor = 1", "minor = 0"), encoding="utf-8")
    result = subprocess.run([exe, "validate", invalid_key], capture_output=True, text=True,
                            timeout=5, creationflags=NO_WINDOW)
    assert result.returncode == 1
    assert "nonzero device type, product code and minor revision" in tomllib.loads(result.stdout)["connection_errors"][0]

    typed_eds = root / "typed-input.eds"
    typed_eds.write_text(
        PROFILE.with_suffix(".eds").read_text(encoding="utf-8")
        .replace("[Assembly]", 'Param2 = 0,,,0,0xC3,2,"Net weight";\n'
                              'Param3 = 0,,,0,0xC1,,"Ready";\n[Assembly]')
        .replace("4, 0x0000,,,32,;", ", 0x0000,,,16,Assem103,,Param2;")
        .replace("[Connection Manager]", 'Assem103 = "Status", "", ,0,,,3,,1,Param3,4,;\n'
                                         '[Connection Manager]'),
        encoding="utf-8",
    )
    imported = subprocess.run([exe, "eds", typed_eds], capture_output=True, text=True,
                              timeout=5, creationflags=NO_WINDOW, check=True)
    typed_profile, = tomllib.loads(imported.stdout)["profiles"]
    assert "output_layout" not in typed_profile
    assert typed_profile["fields"]["T->O size"] == "4 bytes (Assem101 member widths)"
    assert typed_profile["assembly_definition_sizes"] == ["T->O size"]
    layout = typed_profile["input_layout"]
    assert layout["format"] == "Assem101" and layout["skipped_members"] == 0
    assert layout["fields"] == [
        {"name": "Ready", "selection": {"offset": 0, "kind": "Bool", "bit": 3, "big_endian": False}},
        {"name": "Net_weight", "selection": {"offset": 2, "kind": "I16", "big_endian": False}},
    ]
    preflight = subprocess.run([exe, "validate", PROFILE, typed_eds, typed_profile["id"]],
                               capture_output=True, text=True, timeout=5, creationflags=NO_WINDOW,
                               check=True)
    verified = tomllib.loads(preflight.stdout)
    assert verified["connection_valid"] and verified["input"]["payload_bytes"] == 4
    size = next(row for row in verified["origins"] if row["field"] == "T->O size")
    assert size["state"] == "assembly_definition" and size["eds_size_is_layout"]

    mapped = root / "typed-input.toml"
    source = PROFILE.read_text(encoding="utf-8")
    for field in layout["fields"]:
        source += f'\n[[input_fields]]\nname = "{field["name"]}"\n[input_fields.selection]\n'
        for key in ("kind", "offset", "bit"):
            if key in field["selection"]:
                source += f'{key} = {json.dumps(field["selection"][key])}\n'
    mapped.write_text(source.replace("= 1000", "= 8000"), encoding="utf-8")
    for payload, expected in [("08 00 D4 FE", "true"), ("F7 FF D4 FE", "false")]:
        preview = subprocess.run([exe, "decode-input", mapped, payload], capture_output=True, text=True,
                                 timeout=5, creationflags=NO_WINDOW, check=True)
        assert [field["value"] for field in tomllib.loads(preview.stdout)["fields"]] == [expected, "-300"]

    owner_eds = root / "typed-owner.eds"
    owner_eds.write_text(
        typed_eds.read_text(encoding="utf-8")
        .replace("[Connection Manager]", 'Assem102 = "Outputs", "", ,0x0001,,,16,Assem103,,Param2;\n'
                                         '[Connection Manager]')
        .replace("0x02010002", "0x04010002")
        .replace("0x22440305", "0x22440405")
        .replace("Param1,0,,", "Param1,,Assem102,")
        .replace("2C FE", "2C 66"),
        encoding="utf-8",
    )
    imported = subprocess.run([exe, "eds", owner_eds], capture_output=True, text=True,
                              timeout=5, creationflags=NO_WINDOW, check=True)
    owner_profile, = tomllib.loads(imported.stdout)["profiles"]
    assert owner_profile["supported"]
    assert owner_profile["fields"]["O->T header"] == "32-bit Run/Idle"
    assert owner_profile["output_layout"] == {
        "format": "Assem102", "fields": layout["fields"], "skipped_members": 0,
    }
    assert owner_profile["input_layout"] == layout

    configuration_eds = root / "typed-configuration.eds"
    configuration_eds.write_text(
        typed_eds.read_text(encoding="utf-8")
        .replace("[Assembly]", 'Param4 = 0,,,0x0010,0xC6,1,"Read only";\n[Assembly]')
        .replace("[Connection Manager]", 'Assem201 = "Configuration", "", 4,0,,,8,Param4,8,Assem103,,Param2;\n'
                                         '[Connection Manager]')
        .replace("    0,,", "    ,Assem201,"),
        encoding="utf-8",
    )
    imported = subprocess.run([exe, "eds", configuration_eds], capture_output=True, text=True,
                              timeout=5, creationflags=NO_WINDOW, check=True)
    configured_profile, = tomllib.loads(imported.stdout)["profiles"]
    assert configured_profile["fields"]["Config size"] == "4"
    configuration_layout = configured_profile["configuration_layout"]
    assert configuration_layout["format"] == "Assem201" and configuration_layout["skipped_members"] == 1
    assert configuration_layout["fields"] == [
        {"name": "Ready", "selection": {"offset": 1, "kind": "Bool", "bit": 3, "big_endian": False}},
        layout["fields"][1],
    ]
    configuration_toml = root / "staged-configuration.toml"
    configuration_toml.write_text(
        PROFILE.read_text(encoding="utf-8").replace("config_size = 0", "config_size = 4")
        .replace('config_hex = ""', 'config_hex = "A5 08 D4 FE"'),
        encoding="utf-8",
    )
    preflight = subprocess.run([exe, "validate", configuration_toml, configuration_eds, configured_profile["id"]],
                               capture_output=True, text=True, timeout=5, creationflags=NO_WINDOW, check=True)
    assert tomllib.loads(preflight.stdout)["configuration_bytes"] == 4

    def run(case, *command, mode="explicit"):
        result, peer = with_adapter(root, case, [exe, *command], mode)
        assert result.returncode == 0, (result.stdout, result.stderr)
        return result.stdout, peer

    capture_dir = root / "packed-bool-csv"
    receipt, peer = run("packed-bool", "capture", mapped, capture_dir, "2", "0:12:1", mode="normal")
    report = tomllib.loads(receipt)
    assert report["forward_close"] == {"outcome": "confirmed"} and peer["forward_close"]
    part, = capture_dir.glob("*.csv")
    with part.open(newline="", encoding="utf-8") as stream:
        rows = list(csv.DictReader(stream))
    assert len(rows) == report["written"] and report["buffer_overruns"] == 0
    assert {row["Ready"] for row in rows} == {"true", "false"}
    for row in rows:
        fixture_value = peer["value_base"] + int(row["packet_sequence"]) // 16
        assert row["Ready"] == ("true" if fixture_value & 8 else "false")

    identity, _ = run("identity-fallback", "identity", LOCAL, LOCAL)
    readback = tomllib.loads(identity)
    assert readback["identity"]["serial"] == 0x12345678 and "eds_comparison" not in readback
    identity, peer = run("identity-matching-eds", "identity", LOCAL, LOCAL, "--eds", typed_eds)
    assert tomllib.loads(identity)["eds_comparison"] == {"compared_fields": 5, "differences": []}
    assert not peer["forward_close"]
    mismatch_eds = root / "identity-only.eds"
    mismatch_eds.write_text("[Device]\nVendCode = 0x00;\nProdCode = 7;\nMinRev = 2;\n",
                            encoding="utf-16")
    route = "1/2/2/192.0.2.100/1/0"
    identity, peer = run("identity-routed-eds", "identity", LOCAL, LOCAL,
                         "--eds", mismatch_eds, "--route", route, mode="routed")
    readback = tomllib.loads(identity)
    assert readback["io_route"] == route and readback["identity"]["code"] == 1
    assert readback["eds_comparison"] == {"compared_fields": 3, "differences": [
        {"field": "Product code", "eds": 7, "adapter": 1},
        {"field": "Minor revision", "eds": 2, "adapter": 0},
    ]}
    assert not peer["forward_close"]
    read, _ = run("wide-object-path", "read", LOCAL, LOCAL, "0x1234", "0x12345678", "7")
    assert json.loads(read)["data_hex"] == "CA FE"
    all_attrs, _ = run("all-attributes", "read", LOCAL, LOCAL, "1", "1", "all", mode="normal")
    assert bytes.fromhex(json.loads(all_attrs)["data_hex"])[15:] == b"Loopback Adapter"
    rejected, _ = with_adapter(root, "rejected-read",
                               [exe, "read", LOCAL, LOCAL, "1", "1", "0x7f"], "explicit")
    assert rejected.returncode == 1
    failure = json.loads(rejected.stdout)
    assert failure["general_status"] == 0x14 and failure["extended_status"] == [0x0302]
    check_class_info(exe, root)
    check_attribute_list(exe, root)
    check_port_info(exe, root)
    check_tcpip_info(exe, root)
    check_tcpip_diagnostics(exe, root)
    check_acd_info(exe, root)
    check_link_info(exe, root)
    check_link_port_details(exe, root)
    check_lldp_neighbor(exe, root)
    check_lldp_management(exe, root)
    check_file_object(exe, root)
    check_file_upload(exe, root)
    check_dlr_info(exe, root)
    check_dlr_participants(exe, root)
    check_dlr_paging(exe, root)
    check_time_sync(exe, root)
    check_manager_info(exe, root)
    check_connection_data(exe, root)
    check_qos_info(exe, root)
    check_parameter_info(exe, root)
    check_parameter_scaling(exe, root)
    check_parameter_group(exe, root)
    check_parameter_group_all(exe, root)
    check_assembly_info(exe, root)
    check_profile_assemblies(exe, root)
    check_list_services(exe, root)
    check_object_list(exe, root)
    check_instance_list(exe, root)

    saved = root / "saved.toml"
    source = PROFILE.read_text(encoding="utf-8")
    saved.write_text(source + '\n[[app.cip_reads]]\nname = "Serial number"\n'
                     '[app.cip_reads.path]\nclass = 1\ninstance = 1\nattribute = 6\n', encoding="utf-8")
    read, peer = run("saved-read", "read-saved", saved, "Serial number")
    assert json.loads(read)["data_hex"] == "78 56 34 12" and not peer["forward_close"]
    assert json.loads(read)["decoded"] == "0x12345678"

    route_cmd = [exe, "read", LOCAL, LOCAL, "1", "1"]
    routed, peer = run("routed-single", *route_cmd[1:], "6", "--route", "1/3", mode="routed")
    document = json.loads(routed)
    assert document["decoded"] == "0x12345678" and document["reply_from"] == "target"
    assert document["route"] == "1/3" and document["bridge"] == LOCAL
    assert peer["route_hex"] == "0103" and not peer["forward_close"]
    routed, peer = run("routed-multi-hop", *route_cmd[1:], "all", "--route",
                       "1/2/2/192.0.2.100/1/0", mode="routed")
    assert bytes.fromhex(json.loads(routed)["data_hex"])[15:] == b"Loopback Adapter"
    assert bytes.fromhex(peer["route_hex"]) == b"\x01\x02\x12\x0B192.0.2.100\x00\x01\x00"
    extended_read, peer = run("routed-extended-port", *route_cmd[1:], "6", "--route",
                              EXTENDED_PORT_ROUTE, mode="routed")
    report = json.loads(extended_read)
    assert report["route"] == EXTENDED_PORT_ROUTE and report["decoded"] == "0x12345678"
    assert peer["route_hex"] == EXTENDED_PORT_PATH
    for case, route, attr, layer, status, extended in (
        ("route-rejected", "1/7", "6", "router", 1, 0x0311),
        ("routed-target-rejected", "1/3", "0x7f", "target", 0x14, 0x0302),
    ):
        result, _ = with_adapter(root, case, [*route_cmd, attr, "--route", route], "routed")
        assert result.returncode == 1, (result.stdout, result.stderr)
        error = json.loads(result.stdout)
        assert error["reply_from"] == layer and error["general_status"] == status
        assert error["extended_status"] == [extended]
    malformed, _ = with_adapter(root, "route-no-target", [*route_cmd, "6", "--route", "1/5"], "routed")
    assert malformed.returncode == 1 and "omitted the target service" in malformed.stderr
    for route in (
        "1", "1/999", "1/3/", "0/1", "65536/1", "2/239.0.0.1", "1/1/" * 8 + "1/1",
        "2/hex:", "2/hex:01", "2/hex:00A", "2/hex:00é1", "2/hex:" + "FF" * 256,
        MAX_WORD_ROUTE + "/1/1",
    ):
        result = subprocess.run([*route_cmd, "6", "--route", route], capture_output=True,
                                text=True, timeout=4, creationflags=NO_WINDOW)
        assert result.returncode == 1 and any(
            text in result.stderr for text in ("CIP route", "CIP link", "CIP port")
        ), (route, result.stdout, result.stderr)

    routed_profile = root / "routed.toml"
    saved_source = saved.read_text(encoding="utf-8")
    routed_profile.write_text(saved_source.replace("[app.cip_reads.path]", 'route = "1/3"\n[app.cip_reads.path]'),
                              encoding="utf-8")
    routed, _ = run("routed-saved", "read-saved", routed_profile, "Serial number", mode="routed")
    assert json.loads(routed)["route"] == "1/3" and json.loads(routed)["decoded"] == "0x12345678"

    typed = root / "typed-read.toml"
    selection = 'selection = { offset = 1, kind = "U16", big_endian = true, swap = "bytes_in_words" }'
    typed_source = routed_profile.read_text(encoding="utf-8").replace(
        "[app.cip_reads.path]", f"{selection}\n[app.cip_reads.path]")
    typed.write_text(typed_source, encoding="utf-8")
    read, peer = run("routed-typed", "read-saved", typed, "Serial number", mode="routed")
    reply = json.loads(read)
    assert reply["data_hex"] == "78 56 34 12" and reply["reply_from"] == "target"
    assert reply["decoded"] == str(0x3456) and "decode_error" not in reply
    assert reply["selection"] == {"offset": 1, "kind": "U16", "big_endian": True, "bit": None,
                                  "swap": "bytes_in_words", "string_length": None}
    assert not peer["forward_close"]

    short = root / "short-typed-reply.toml"
    short.write_text(typed_source.replace(selection, 'selection = { offset = 3, kind = "U16" }')
                     .replace('route = "1/3"\n', ""), encoding="utf-8")
    read, _ = run("short-typed", "read-saved", short, "Serial number")
    reply = json.loads(read)
    assert reply["data_hex"] == "78 56 34 12" and reply["decoded"] is None
    assert reply["decode_error"] == "Selection at byte 3 needs 2 bytes. Reply has 4 bytes."

    def saved_request(name, attribute, options=""):
        return (f'\n[[app.cip_reads]]\nname = "{name}"\n{options}'
                f'path = {{ class = 1, instance = 1, attribute = {attribute} }}\n')

    short_field = saved_request("Short typed reply", 6, 'selection = { offset = 3, kind = "U16" }\n')
    product_name = saved_request("Product name", 7)
    all_ok = root / "all-saved-reads.toml"
    all_ok.write_text(typed_source + short_field + product_name, encoding="utf-8")
    read, peer = run("all-saved", "read-saved-all", all_ok, mode="saved-reads")
    results = json.loads(read)["results"]
    assert [item["status"] for item in results] == ["success"] * 3
    assert results[0]["decoded"] == str(0x3456) and results[0]["route"] == "1/3"
    assert results[1]["decoded"] is None and results[1]["data_hex"] == "78 56 34 12"
    assert "decode_error" in results[1] and results[2]["decoded"] == "Loopback Adapter"
    assert peer["registrations"] == 1 and peer["unregistered"]
    assert len(peer["explicit_requests"]) == 3 and not peer["forward_close"]

    mixed = root / "mixed-saved-reads.toml"
    mixed.write_text(
        typed_source + saved_request("Rejected route", 6, 'route = "1/7"\n')
        + saved_request("Rejected target", 127, 'route = "1/3"\n') + product_name
        + saved_request("Peer closes during read", 126) + saved_request("Unread", 4),
        encoding="utf-8",
    )
    read, peer = with_adapter(root, "mixed-saved", [exe, "read-saved-all", mixed], "saved-reads")
    assert read.returncode == 1, (read.stdout, read.stderr)
    report = json.loads(read.stdout)
    assert report["adapter_or_bridge"] == report["local_ip"] == LOCAL
    results = report["results"]
    assert [item["name"] for item in results] == [
        "Serial number", "Rejected route", "Rejected target", "Product name", "Peer closes during read", "Unread",
    ]
    assert [item["status"] for item in results] == [
        "success", "cip_rejected", "cip_rejected", "success", "exchange_failed", "not_attempted",
    ]
    assert results[1]["reply_from"] == "router" and results[1]["extended_status"] == [0x0311]
    assert results[2]["reply_from"] == "target" and results[2]["extended_status"] == [0x0302]
    assert results[3]["decoded"] == "Loopback Adapter" and results[4]["error"]
    assert peer["registrations"] == 1 and len(peer["explicit_requests"]) == 5

    serial = saved_request("Serial with selection", 6, selection + "\n")
    all_attributes = ('\n[[app.cip_reads]]\nname = "Identity object"\n'
                      'path = { class = 1, instance = 1 }\n')
    connected_args = ("--connected", "--multiple-service-packet")
    for mode, additional, wanted in (
        ("success", "", ["success"] * 3),
        ("partial", saved_request("Unsupported attribute", 127),
         ["success", "cip_rejected", "success", "success"]),
    ):
        packet = root / f"multiple-service-{mode}.toml"
        packet.write_text(source + product_name + additional + serial + all_attributes, encoding="utf-8")
        result, peer = with_adapter(
            root, f"multiple-service-{mode}",
            [exe, "read-saved-all", packet, "--multiple-service-packet"], "multiple-service",
        )
        assert result.returncode == (1 if additional else 0), (result.stdout, result.stderr)
        replies = json.loads(result.stdout)["results"]
        assert [item["status"] for item in replies] == wanted
        assert replies[0]["decoded"] == "Loopback Adapter"
        assert replies[-2]["decoded"] == str(0x3456) and replies[-2]["data_hex"] == "78 56 34 12"
        assert bytes.fromhex(replies[-1]["data_hex"])[15:] == b"Loopback Adapter"
        if additional:
            assert replies[1]["general_status"] == 0x14 and replies[1]["extended_status"] == [0x0302]
        assert peer["registrations"] == 1 and peer["unregistered"] and not peer["forward_close"]
        [request] = peer["explicit_requests"]
        assert bytes.fromhex(request)[:6] == bytes.fromhex("0A 02 20 02 24 01")
        route, route_hex = ("1/3", "0103") if additional else (
            "1/2/2/192.0.2.100/1/0", "0102120b3139322e302e322e313030000100",
        )
        routed_packet = root / f"routed-packet-{mode}.toml"
        routed_packet.write_text(packet.read_text(encoding="utf-8").replace(
            "[[app.cip_reads]]\n", f'[[app.cip_reads]]\nroute = "{route}"\n'), encoding="utf-8")
        result, peer = with_adapter(
            root, f"routed-packet-{mode}",
            [exe, "read-saved-all", routed_packet, "--multiple-service-packet"], "multiple-service",
        )
        assert result.returncode == (1 if additional else 0), (result.stdout, result.stderr)
        routed = json.loads(result.stdout)
        assert routed["results"] == [
            {**reply, "route": route, "bridge": LOCAL, "reply_from": "target"} for reply in replies
        ]
        assert peer["registrations"] == 1 and peer["unregistered"] and not peer["forward_close"]
        assert len(peer["explicit_requests"]) == 1 and peer["route_hex"] == route_hex
        assert peer["embedded_hex"] == request

        case = f"class3-packet-{mode}"
        result, peer = with_adapter(root, case, [exe, "read-saved-all", packet, *connected_args], "class3-packet")
        assert result.returncode == (1 if additional else 0), (result.stdout, result.stderr)
        connected = json.loads(result.stdout)
        assert connected["forward_close"] == {"outcome": "confirmed"}
        assert connected["results"] == replies and "packet_error" not in connected
        assert peer["connected_requests"] == [request]
        assert peer["registrations"] == 1 and peer["unregistered"] and peer["forward_close"]

    packet = root / "multiple-service-success.toml"
    result, peer = with_adapter(
        root, "class3-packet-close-reject", [exe, "read-saved-all", packet, "--multiple-service-packet", "--connected"],
        "class3-packet-close-reject",
    )
    assert result.returncode == 1, (result.stdout, result.stderr)
    connected = json.loads(result.stdout)
    assert connected["forward_close"] == {
        "outcome": "rejected", "general_status": 1, "extended_status": [0x0107],
    }
    assert [read["status"] for read in connected["results"]] == ["success"] * 3
    assert peer["forward_close"] and len(peer["connected_requests"]) == 1

    routed_sequential = root / "class3-routed-sequential.toml"
    routed_sequential.write_text(source + "".join(
        saved_request(name, attribute, 'route = "1/3"\n') for name, attribute in
        (("Product name", 7), ("Unsupported attribute", 127), ("Serial number", 6))
    ), encoding="utf-8")
    limits = root / "oversize-connected-path.toml"
    limits.write_text(routed_sequential.read_text(encoding="utf-8").replace("1/3", MAX_WORD_ROUTE),
                      encoding="utf-8")
    oversized = subprocess.run([exe, "read-saved-all", limits, "--connected"],
                               capture_output=True, text=True, timeout=4, creationflags=NO_WINDOW)
    assert oversized.returncode == 1 and (
        "Class 3 connection path exceeds 255 words including the Message Router" in oversized.stderr
    ), oversized
    routed_extended = root / "class3-routed-extended.toml"
    routed_extended.write_text(routed_sequential.read_text(encoding="utf-8").replace("1/3", EXTENDED_PORT_ROUTE),
                               encoding="utf-8")
    routed_connected_packet = root / "class3-routed-packet.toml"
    multi_hop = "1/2/2/192.0.2.100/1/0"
    routed_connected_packet.write_text((root / "routed-packet-partial.toml").read_text(encoding="utf-8")
                                       .replace('route = "1/3"', f'route = "{multi_hop}"'), encoding="utf-8")
    multi_hop_path = "0102120b3139322e302e322e31303000010020022401"
    for label, mode, profile, flags, route, path, request_count, exit_code, expected_statuses in (
        ("sequential", "class3-routed", routed_sequential, ["--connected"], "1/3",
         "010320022401", 3, 1, ["success", "cip_rejected", "success"]),
        ("extended", "class3-routed-extended-port", routed_extended, ["--connected"], EXTENDED_PORT_ROUTE,
         EXTENDED_PORT_PATH + "20022401", 3, 1, ["success", "cip_rejected", "success"]),
        ("success", "class3-routed-packet", root / "routed-packet-success.toml", connected_args, multi_hop,
         multi_hop_path, 1, 0, ["success"] * 3),
        ("mixed", "class3-routed-packet", routed_connected_packet, connected_args, multi_hop,
         multi_hop_path, 1, 1, ["success", "cip_rejected", "success", "success"]),
        ("unsupported", "class3-routed-packet-unsupported", routed_connected_packet, connected_args, multi_hop,
         multi_hop_path, 1, 1, []),
    ):
        result, peer = with_adapter(root, f"class3-routed-{label}", [exe, "read-saved-all", profile, *flags], mode)
        assert result.returncode == exit_code, (result.stdout, result.stderr)
        reply = json.loads(result.stdout)
        assert reply["connection_route"] == route and reply["forward_close"] == {"outcome": "confirmed"}
        assert [item["status"] for item in reply["results"]] == expected_statuses
        if expected_statuses:
            assert all(item["route"] == route and item["bridge"] == LOCAL and item["reply_from"] == "target"
                       for item in reply["results"])
            assert reply["results"][0]["decoded"] == "Loopback Routed Target"
            serial_index = 1
            if "cip_rejected" in expected_statuses:
                assert reply["results"][1]["extended_status"] == [0x0302]
                serial_index = 2
            assert reply["results"][serial_index]["data_hex"] == "78 56 34 12"
            assert "packet_error" not in reply
        else:
            assert reply["packet_error"] == {"general_status": 8, "extended_status": []}
        assert peer["open_path_hex"] == peer["close_path_hex"] == path
        assert peer["registrations"] == 1 and peer["unregistered"] and peer["forward_close"]
        assert len(peer["connected_requests"]) == request_count and "cyclic_io" not in peer

    result, peer = with_adapter(
        root, "class3-routed-open-reject", [exe, "read-saved-all", routed_sequential, "--connected"],
        "class3-routed-open-reject",
    )
    assert result.returncode == 1 and not result.stdout
    assert "Class 3 Forward_Open via 1/3" in result.stderr and "0x0311" in result.stderr
    assert peer["open_path_hex"] == "010320022401" and peer["unregistered"]
    assert "connected_requests" not in peer and not peer["forward_close"]

    check_split_packets(exe, root, source)
    check_size_rejection_splits(exe, root, source)
    check_directional_class3_sizes(exe, root, source)
    check_class3_open_size_rejections(exe, root, source)
    check_class3_open_rpi_rejection(exe, root, source)

    for label, route in (("direct", None), ("routed", multi_hop)):
        large = root / f"class3-large-{label}.toml"
        reads = "".join(saved_request(f"Field {i}", 7, f'route = "{route}"\n' if route else "")
                        for i in range(50))
        large.write_text(source + "\n[app]\ncip_class3_size = 4002\n" + reads, encoding="utf-8")
        mode = "class3-routed-large-packet" if route else "class3-large-packet"
        result, peer = with_adapter(root, mode, [exe, "read-saved-all", large, *connected_args], mode)
        assert result.returncode == 0, (result.stdout, result.stderr)
        reply = json.loads(result.stdout)
        assert reply["class3_size"] == 4002 and reply["large_forward_open"] is True
        assert reply.get("connection_route") == route and reply["forward_close"] == {"outcome": "confirmed"}
        assert len(reply["results"]) == 50 and all(item["status"] == "success" for item in reply["results"])
        assert peer["class3_size"] == 4002 and peer["open_service"] == 0x5B
        [request] = peer["connected_requests"]
        assert len(bytes.fromhex(request)) == 508 and min(peer["connected_reply_sizes"]) > 504
        assert peer["unregistered"] and peer["forward_close"] and "cyclic_io" not in peer
        if route:
            assert peer["open_path_hex"] == peer["close_path_hex"] == multi_hop_path

    standard = root / "class3-standard-511.toml"
    standard.write_text(source + "\n[app]\ncip_class3_size = 511\n" + product_name, encoding="utf-8")
    result, peer = with_adapter(root, "class3-sized", [exe, "read-saved-all", standard, "--connected"], "class3-sized")
    assert result.returncode == 0, (result.stdout, result.stderr)
    reply = json.loads(result.stdout)
    assert reply["class3_size"] == 511 and reply["large_forward_open"] is False
    assert peer["class3_size"] == 511 and peer["open_service"] == 0x54 and peer["forward_close"]

    result, peer = with_adapter(
        root, "class3-large-open-reject",
        [exe, "read-saved-all", root / "class3-large-direct.toml", *connected_args], "class3-large-open-reject",
    )
    assert result.returncode == 1 and not result.stdout
    assert "Class 3 Large Forward_Open" in result.stderr and "0x0126" in result.stderr and "0x01F8" in result.stderr
    assert peer["open_service"] == 0x5B and peer["registrations"] == 1 and peer["unregistered"]
    assert "connected_requests" not in peer and not peer["forward_close"]

    for size, message in ((8, "read needs 8 CIP bytes"), (4003, "Class 3 connection size must be")):
        invalid_size = root / f"class3-size-{size}.toml"
        invalid_size.write_text(source + f"\n[app]\ncip_class3_size = {size}\n" + product_name, encoding="utf-8")
        result = subprocess.run([exe, "read-saved-all", invalid_size, "--connected"],
                                capture_output=True, text=True, timeout=4, creationflags=NO_WINDOW)
        assert result.returncode == 1 and message in result.stderr, (result.stdout, result.stderr)

    for route, error, status in [
        ("1/7", "CIP router rejected Unconnected Send", "0x0311"),
        ("1/8", "CIP target rejected read", "0x08"),
    ]:
        profile = root / f"routed-packet-{route[-1]}-rejected.toml"
        profile.write_text((root / "routed-packet-partial.toml").read_text(encoding="utf-8")
                           .replace('route = "1/3"', f'route = "{route}"'), encoding="utf-8")
        result, peer = with_adapter(
            root, f"routed-packet-{route[-1]}-rejected",
            [exe, "read-saved-all", profile, "--multiple-service-packet"], "multiple-service",
        )
        assert result.returncode == 1 and not result.stdout, (result.stdout, result.stderr)
        assert f"Multiple Service Packet via {route}: {error}" in result.stderr and status in result.stderr
        assert len(peer["explicit_requests"]) == 1 and peer["unregistered"] and not peer["forward_close"]

    split_routes = root / "routed-packet-split.toml"
    split_routes.write_text((root / "routed-packet-partial.toml").read_text(encoding="utf-8")
                            .replace('route = "1/3"', 'route = "1/7"', 1), encoding="utf-8")
    for profile in (all_ok, split_routes):
        result = subprocess.run([exe, "read-saved-all", profile, "--multiple-service-packet"],
                                capture_output=True, text=True, timeout=4, creationflags=NO_WINDOW)
        assert result.returncode == 1 and "requires one shared route or all direct reads" in result.stderr
    for profile, flags in ((all_ok, ["--connected"]), (split_routes, connected_args)):
        result = subprocess.run([exe, "read-saved-all", profile, *flags],
                                capture_output=True, text=True, timeout=4, creationflags=NO_WINDOW)
        assert result.returncode == 1 and "requires one shared route or all direct reads" in result.stderr

    empty = subprocess.run([exe, "read-saved-all", PROFILE], capture_output=True, text=True,
                           timeout=4, creationflags=NO_WINDOW)
    assert empty.returncode == 1 and "no saved CIP reads" in empty.stderr

    invalid = root / "invalid-typed-read.toml"
    invalid.write_text(typed_source.replace(selection, 'selection = { offset = 0, kind = "Bool", bit = 8 }'),
                       encoding="utf-8")
    checked = subprocess.run([exe, "read-saved", invalid, "Serial number"], capture_output=True,
                             text=True, timeout=4, creationflags=NO_WINDOW)
    assert checked.returncode == 1 and "Bit index must be" in checked.stderr

    profile = root / "keyed-large.toml"
    profile.write_text(
        ("large_forward_open = true\n" + source).replace("input_size = 4", "input_size = 600")
        .replace("= 1000", "= 8000").replace("offset = 0", "offset = 596")
        + "\n[electronic_key]\nvendor = 1\ndevice_type = 12\nproduct = 1\nmajor = 1\nminor = 0\n",
        encoding="utf-8",
    )
    capture, peer = run("keyed-large", "capture", profile, root / "capture", "1", "1:12:1",
                        mode="large-keyed")
    result = tomllib.loads(capture)
    assert result["forward_close"] == {"outcome": "confirmed"} and peer["forward_close"]
    assert result["actual_to_us"] == result["actual_ot_us"] == 8000 and peer["ot_invalid"] == 0
    assert result["buffer_overruns"] == 0 and result["sequence_gaps"] == 0
    files = list((root / "capture").glob("*.csv"))
    assert len(files) == 1
    with files[0].open(newline="", encoding="utf-8") as stream:
        rows = list(csv.DictReader(stream))
    assert len(rows) == result["written"] > 0
    assert all(int(row["value"]) == 0xA1B2C3D4 for row in rows)
    print(f"Discovery, direct and routed CIP reads, identity fallback and keyed Large Forward_Open passed ({len(rows)} CSV rows).")
    check_routed_input(exe, root, source)


if __name__ == "__main__":
    main()
