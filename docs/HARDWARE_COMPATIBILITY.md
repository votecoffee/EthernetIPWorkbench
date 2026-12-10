# Hardware compatibility

Use this matrix to choose a starting profile and see which capabilities still need a physical test. A result applies to the tested topology, profile and Workbench build. Simulator checks have their own table.

## Physical bench evidence

The runs below used a private 32-byte Class 1 unicast input-only profile with a zero-byte output heartbeat and no configuration payload. They were headless CLI captures from November 2026. The exact Workbench build is unrecorded, so all four cases still need requalification on a pinned build. The device model, revision details and raw receipts are indexed in the ignored bench directory.

| Capability | Topology | Requested O→T / T→O | Forward_Open O→T / T→O | Historical result |
|---|---|---|---|---|
| Identity and cyclic input | Direct cable | 8 / 8 ms | 8 / 8 ms | Completed 20 s. Receive sequence gaps were observed. |
| Sustained cyclic input | Direct cable | 1 / 1 ms | 1 / 1 ms | Timed out after about 1.2 s of input samples. |
| Sustained cyclic input | Switched bench path | 8 / 8 ms | 8 / 8 ms | A 20 s trial timed out after about 10 s of input samples. |
| Sustained cyclic input | Switched bench path | 1 / 1 ms | 1 / 1 ms | A 30 s trial timed out after about 10 s of input samples. |

Both link paths still need the [physical GUI and logger acceptance sequence](../VERIFICATION.md#physical-bench-acceptance). A second physical adapter family, a physical bridge or multicast path, and physical output or configuration changes remain unqualified in this matrix.

## Software adapter and simulator evidence

| Target | Topology | Capability | Evidence |
|---|---|---|---|
| OpENer sample adapter 2.3 at `0e1ab7ee` | Windows localhost | EDS Connection2, 32-byte unicast input-only at 30 ms | Both 60 s runs logged all accepted samples and reported receive sequence gaps. [OpENer compatibility](../VERIFICATION.md#opener-compatibility) |
| OpENer sample adapter 2.3 at `0e1ab7ee` | Windows localhost | Exclusive Owner, Run/Idle, configuration and output readback | The sample adapter reflected the staged output buffers and confirmed Forward_Close. [Exclusive Owner check](../VERIFICATION.md#routed-class-1-exclusive-owner) |
| Python adapter fixture | Windows localhost | Baseline and sustained target runs with the CLI and CSV | The full sequence recorded packet gaps and watchdog timeouts. Short runs also exercise qualification receipt handling. [Headless bench sequence](../VERIFICATION.md#headless-bench-sequence) |
| Python adapter fixture | Windows localhost | GUI report and CSV collection | All four shortened runs passed the offline report review. [Saved GUI qualification review](../VERIFICATION.md#saved-gui-qualification-review) |
| Local bridge fixture and OpENer | Windows localhost | Routed multicast input-only, listen-only and Exclusive Owner | Fixture evidence covers forwarding, group selection, ownership and close. [Routed multicast checks](../VERIFICATION.md#routed-multicast-class-1-input) |

## Record a result

For each combination of adapter model, firmware, EDS revision, topology, Workbench build and feature, save a short record beside the generated receipts. Add a new matrix row when a combination changes. Use `Pass` when the exact acceptance criteria were met, `Fail` when an attempt missed a criterion, `Blocked` when a prerequisite prevented the attempt, and `Untested` when no attempt was made. Use `Historical observation` when partial provenance makes a run useful without qualifying a build.

| Record field | What to retain |
|---|---|
| Run and target | UTC date, physical or software target, make and exact model, firmware, CIP Identity revision, EDS revision and hash, and any unknowns. |
| Workbench and profile | Commit or published executable hash, Windows build, GUI or CLI, profile and EDS connection ID, assembly instances and lengths, header mode, scheduler and logged field selection. |
| Topology | Scanner NIC, direct cable or switch, switch or bridge identity and firmware where available, route and unicast or multicast. Keep addresses, serials and raw profiles private. |
| Connection and timing | Requested RPIs and Forward_Open intervals per direction, measured send and receive p50, p95, p99 and longest gap, target duration and measured sample span. State whether timing came from socket timestamps, CSV or a wire trace. |
| Loss and shutdown | Receive sequence gaps, duplicates and invalid packets, producer skips, timeout and CIP status, samples seen and written, overruns, disk errors and confirmed or unconfirmed Forward_Close. |
| Feature outcome | Criteria, result, readback for any authorized writes, and evidence links. Use the generated reports, checked CSV parts and any trace needed to confirm the outcome. |

For input-only CLI runs, the [headless qualification runner](../README.md#run-the-headless-bench-sequence) saves the effective profiles, trial reports and `qualification.toml`. For the GUI, save each run report after disconnect and flush, then [review the saved qualification](OPERATIONS.md#review-saved-gui-qualification-runs). Use a separate record for each network topology and keep raw evidence under ignored `.local/`. Submit a sanitized summary with new public rows.
