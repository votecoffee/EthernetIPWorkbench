---
name: ethernetip-change-verification
description: Select and run focused EthernetIPWorkbench checks for Rust, CLI, headless GUI, capture, integration, documentation or Windows packaging changes.
---

# EthernetIPWorkbench change verification

Inspect the diff and identify the changed user entry points. Use [Build and choose checks](../../../docs/DEVELOPMENT.md#build-and-choose-checks) in the source checkout for current commands, prerequisites, ignored GUI tests and fixture modes. Use fresh output paths and run local fixtures headlessly.

| Changed surface | Select checks that exercise the change |
|---|---|
| Documentation, skills or sample settings | Check links, examples and skill metadata. Validate changed profiles offline. For a bundled file, check the package asset list and that the committed file resolves through the packager. |
| Rust code or public CLI | Run the formatting check and relevant locked Rust tests. Rebuild the release binary before its harness. For EDS, mapping, capture and general CLI coverage, start with `tools/test_cli.py`. For explicit CIP and routing, use `tools/test_explore.py` and select direct, routed and rejection cases as applicable. |
| Cyclic I/O, timing or CSV | Select the documented cyclic fixture and separately check requested and actual intervals, socket spacing and losses. Use `tools/test_recovery.py` for reconnect or writer failures. Use `tools/test_cli.py --qualification` for the supervisor and `tools/test_gui_qualification.py` for the saved GUI review. |
| GUI workflows | Run the target test with the assembly-scanner test executable and its documented fixture mode. Test the same entry point an operator uses, such as Explore selection or Devices profile restore. Use windows and screen capture only if explicitly requested in the current chat. |
| Reviewed writes | Use `tools/test_explicit_write.py` for offline staging and localhost apply. Select identity mismatch, current-value check, acknowledgment, readback and close cases when those paths change. Exercise output and configuration behavior against supported local fixtures. |
| HTTP, MQTT or shared memory | Use `tools/test_integration.py` and add `--serve` for changes to headless serving. Use the matching C# harness if its consumer contract changes. Use the paired feed benchmark when measuring timing impact. |
| Windows release or packaging | Follow [Package and document evidence](../../../docs/DEVELOPMENT.md#package-and-document-evidence). Verify ZIP integrity, manifest and embedded commit, then smoke-test the changed public entry point from a fresh extraction. |

Use the pinned OpENer harness when independent stack behavior matters. Record the specific unsupported responses it returned as well as successful operations. For physical claims, use the [bench handoff skill](../ethernetip-bench-handoff/SKILL.md) and keep hardware checks distinct from localhost results.

Record the command and exit status, Workbench build, host and fixture, evidence path and pass, fail, blocked or untested for each relevant check. Retain a meaningful failed receipt when retrying. If a failure looks pre-existing, compare the same check on the baseline before attributing it to the change. Record the packaging commit when testing a release artifact.
