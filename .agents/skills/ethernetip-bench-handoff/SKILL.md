---
name: ethernetip-bench-handoff
description: Prepare an EthernetIPWorkbench physical adapter test, hand it to the operator, or audit the returned evidence for Class 1 I/O and explicit CIP interoperability.
---

# EthernetIPWorkbench bench handoff

Use the [physical bench acceptance criteria](../../../VERIFICATION.md#physical-bench-acceptance) and the [compatibility matrix](../../../docs/HARDWARE_COMPATIBILITY.md). Treat the requested device, profile, topology and build as the scope of the result.

## Prepare the handoff

Fill in the following fields in a private run note under ignored `.local/`. Mark missing values explicitly so an operator can finish the setup. Keep the new capture directory separate from the handoff so the qualification runner can create it.

| Field | Record before running |
|---|---|
| Test and operator | Feature, acceptance criteria, who will operate the bench, permitted target and allowed read or write operations. |
| Target | Exact adapter and bridge models and firmware, CIP identity including serial, EDS revision and hash, and the selected connection ID or manual setup. |
| Topology | Private adapter/bridge and scanner NIC addresses, direct cable or switch, documented route, unicast or multicast and any existing controlling connection. |
| Effective profile | Workbench commit or executable SHA-256, host/NIC and capture disk, saved TOML, assembly instances and lengths, Run/Idle per direction, configuration bytes, both RPIs, scheduler and CSV columns. |
| Run and stop | Exact CLI arguments or GUI actions, planned duration, new capture directory, expected reports, abort conditions and any approved restore or settle steps. |

Run the offline profile check, inspect capture validity, and use `decode-input` if a known sample is available. Resolve unexpected effective sizes or ownership before opening I/O. Use the private profile and current adapter settings when the installed EDS describes a different payload size.

Choose the handoff mode:

- **Plan only.** Record the missing prerequisites and supply commands with placeholders. Keep work offline.
- **Operator executes.** Supply the reviewed commands or GUI actions, criteria, stop steps, and the files to return. Record the physical check as pending.
- **Authorized execution.** Use the approved bench endpoint, NIC and route. Confirm the current identity before opening and pin vendor, type, product and serial for the session. Use input-only where supported, with zero output and configuration bytes and O→T Run/Idle disabled. Obtain separate approval for taking output ownership, asserting Run or sending output, configuration or explicit write bytes. Record initial values and the approved readback and restore procedure. After an unconfirmed write or close, verify device state before another attempt.

## Run and review

- **Headless Class 1.** Follow the [headless qualification runner](../../../README.md#run-the-headless-bench-sequence). It starts at 8 ms for 15 seconds and tries three 60-second runs at 1 ms. Save `qualification.toml`, effective profiles, per-run `capture.toml` and CSV parts. Record each intended link path separately.
- **GUI and logger acceptance.** Use the same durations and every-packet recording. Start capture before connecting. After each run, disconnect, flush, and save the GUI report beside its CSV parts. Run the [offline GUI qualification review](../../../docs/OPERATIONS.md#review-saved-gui-qualification-runs) with the baseline report first, then the three trials, the verified identity and the actual topology. Keep the full JSON and any Markdown summary.
- **Other interoperability features.** Use the matching [operator procedure](../../../docs/OPERATIONS.md) and the approved scope. Keep the raw CIP result and any readback alongside the expected result. For routed or multicast I/O, retain the connection IDs and endpoints to correlate scanner reports with a trace when one is needed.

Record requested RPIs, Forward_Open intervals, socket timing and saved-row timing separately. A full qualification requires complete runs, matching negotiated intervals, confirmed closes, and packet and sample counters that satisfy the acceptance criteria. Retain observed gaps, producer skips, timeouts, CSV overruns, disk errors and unresolved results. Report each case as pass, fail, blocked or untested. Keep simulator results and historical runs with incomplete provenance separate. Publish a sanitized matrix summary and keep raw receipts private.
