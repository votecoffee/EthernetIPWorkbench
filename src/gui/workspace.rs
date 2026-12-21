use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) enum Tab {
    Operator,
    #[default]
    Device,
    Explore,
    Inputs,
    Outputs,
    Logging,
    Mappings,
    Integration,
    Diagnostics,
}

#[cfg(test)]
mod tests {
    use super::*;
    use assembly_scanner::explicit::{ReadPath, SavedRead};

    fn draw(
        device: &mut Device,
        ctx: &egui::Context,
        size: egui::Vec2,
    ) -> Vec<(String, egui::Rect)> {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| device.show(ctx, &[]));
        let mut labels = Vec::new();
        fn collect(shape: egui::epaint::Shape, labels: &mut Vec<(String, egui::Rect)>) {
            match shape {
                egui::epaint::Shape::Text(text) => {
                    labels.push((
                        text.galley.job.text.clone(),
                        egui::Rect::from_min_size(text.pos, text.galley.size()),
                    ));
                }
                egui::epaint::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, labels);
                    }
                }
                _ => {}
            }
        }
        for shape in output.shapes {
            collect(shape.shape, &mut labels);
        }
        labels
    }

    #[test]
    fn tabs_isolate_workflows_and_keep_connection_actions_visible() {
        for size in [egui::vec2(900.0, 580.0), egui::vec2(1240.0, 860.0)] {
            let ctx = egui::Context::default();
            let mut device = Device::new(1, None);
            device.status.network_error = Some("Simulated transport error".into());
            let saved = device.snapshot();
            for tab in Tab::ALL {
                device.tab = tab;
                draw(&mut device, &ctx, size);
                let labels = draw(&mut device, &ctx, size);
                assert!(
                    labels
                        .iter()
                        .any(|(text, _)| text == "Simulated transport error")
                );
                for label in [
                    "Connect…",
                    "Record CSV…",
                    "Profiles…",
                    "Device",
                    "Explore",
                    "Inputs",
                    "Outputs",
                    "Logging",
                    "Mappings",
                    "Integration",
                    "Diagnostics",
                ] {
                    let (_, bounds) = labels
                        .iter()
                        .find(|(text, _)| text == label)
                        .unwrap_or_else(|| panic!("{label} missing from {tab:?}"));
                    assert!(
                        bounds.min.x >= 0.0 && bounds.max.x <= size.x,
                        "{label} {bounds:?}"
                    );
                    assert!(
                        bounds.min.y >= 0.0 && bounds.max.y <= size.y,
                        "{label} {bounds:?}"
                    );
                }
                for (page, heading) in [
                    (Tab::Device, "Device setup"),
                    (Tab::Explore, "Explore EtherNet/IP"),
                    (Tab::Inputs, "Live inputs"),
                    (Tab::Outputs, "Stage and apply outputs"),
                    (Tab::Logging, "CSV logging"),
                    (Tab::Mappings, "Assembly mappings"),
                    (Tab::Integration, "Software integration"),
                    (Tab::Diagnostics, "Connection diagnostics"),
                ] {
                    assert_eq!(
                        labels.iter().any(|(text, _)| text == heading),
                        page == tab,
                        "{tab:?} {heading}"
                    );
                }
                assert_eq!(device.snapshot(), saved);
                assert!(device.connection.is_none() && device.capture.is_none());
            }
        }
    }

    fn click(device: &mut Device, ctx: &egui::Context, size: egui::Vec2, label: &str) {
        draw(device, ctx, size);
        let labels = draw(device, ctx, size);
        let (_, bounds) = labels
            .iter()
            .find(|(text, _)| text == label)
            .unwrap_or_else(|| panic!("Missing control {label}"));
        let pos = bounds.center();
        for pressed in [true, false] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events: vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| device.show(ctx, &[]));
        }
    }

    #[test]
    fn operator_window_can_be_entered_in_seconds() {
        let mut device = Device::new(1, None);
        device.toml_path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/samples/operator-loopback.toml"
        )
        .into();
        device.load_profile();
        assert!(device.error.is_none(), "{:?}", device.error);
        let ctx = egui::Context::default();
        let size = egui::vec2(1000.0, 700.0);
        let current_window = |device: &Device| {
            device
                .preferences
                .operator
                .as_ref()
                .unwrap()
                .signal_stats
                .as_ref()
                .unwrap()
                .window_ms
        };
        draw(&mut device, &ctx, size);
        let labels = draw(&mut device, &ctx, size);
        assert!(labels.iter().any(|(label, _)| label == "Averaging window"));
        let old_value = labels
            .iter()
            .map(|(label, _)| label.as_str())
            .find(|label| {
                label
                    .strip_suffix(" s")
                    .is_some_and(|s| s.parse::<f64>() == Ok(1.0))
            })
            .expect("the averaging control displays seconds");

        click(&mut device, &ctx, size, old_value);
        let send = |device: &mut Device, event| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events: vec![event],
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| device.show(ctx, &[]));
        };
        send(&mut device, egui::Event::Text("2.375".into()));
        assert_eq!(current_window(&device), 1000);
        send(
            &mut device,
            egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
        );
        draw(&mut device, &ctx, size);
        assert_eq!(current_window(&device), 2375);
    }

    #[test]
    fn edits_and_reviews_compatible_electronic_keying() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = Device::new(1, None);
        device.settings.electronic_key = Some(model::ElectronicKey {
            vendor: 1,
            device_type: 12,
            product: 65001,
            major: 2,
            minor: 2,
            compatible: false,
        });
        device.writes_confirmed = true;
        click(&mut device, &ctx, size, "Configuration and advanced timing");
        click(&mut device, &ctx, size, "Compatible revision matching");
        assert!(device.settings.electronic_key.unwrap().compatible);
        assert!(!device.writes_confirmed);
        device.connect_dialog = true;
        draw(&mut device, &ctx, size);
        assert!(
            draw(&mut device, &ctx, size)
                .iter()
                .any(|(text, _)| { text == "Electronic key · 1:12:65001 2.2 (compatible mode)" })
        );
        assert!(device.connection.is_none());
    }

    fn rejected_open_report(settings: model::Settings, expected_status: [&str; 2]) -> toml::Value {
        let directory = crate::gui::tests::temporary("gui-open-rejection");
        let mut device = Device::new(1, None);
        device.settings = settings;
        device.preferences.directory = directory.display().to_string();
        device.start_capture();
        device.connect(&[]);
        crate::gui::tests::poll_until(&mut device, |device| {
            device.status.state == "Error" && !device.link_busy()
        });
        device.tab = Tab::Diagnostics;
        let ctx = egui::Context::default();
        let labels = draw(&mut device, &ctx, egui::vec2(1240.0, 1100.0));
        assert!(
            labels.iter().any(|(text, _)| expected_status
                .iter()
                .all(|expected| text.contains(*expected))),
            "{expected_status:?}"
        );

        device.stop_capture();
        let saved = device.save_run_report().unwrap();
        let mut report: toml::Table =
            toml::from_str(&std::fs::read_to_string(saved).unwrap()).unwrap();
        let connection = report.remove("connection").unwrap();
        assert!(connection.get("forward_close").is_none());
        drop(device);
        for entry in std::fs::read_dir(&directory).unwrap() {
            std::fs::remove_file(entry.unwrap().path()).unwrap();
        }
        std::fs::remove_dir(directory).unwrap();
        connection
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode size-reject-to"]
    fn diagnostics_displays_and_saves_forward_open_size_rejection() {
        let connection = rejected_open_report(
            model::Settings {
                input_run_idle: true,
                ..Default::default()
            },
            [
                "0x0128, 0x0006",
                "T->O size rejected (10 wire bytes requested)",
            ],
        );
        let detail = &connection["forward_open_size_rejection"];
        assert_eq!(detail["direction"].as_str(), Some("target_to_originator"));
        assert_eq!(detail["requested_to_bytes"].as_integer(), Some(10));
        assert_eq!(detail["reported_max_bytes"].as_integer(), Some(6));
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode rpi-reject-both"]
    fn diagnostics_displays_and_saves_forward_open_rpi_rejection() {
        let connection = rejected_open_report(
            model::Settings {
                output_rpi_us: 8000,
                ..Default::default()
            },
            ["0x0112, 0x0402", "T->O required 100000 µs"],
        );
        assert!(connection.get("actual_to_us").is_none());
        let detail = &connection["forward_open_rpi_rejection"];
        assert_eq!(detail["requested_to_us"].as_integer(), Some(1000));
        assert_eq!(detail["peer_ot"]["kind"].as_str(), Some("minimum"));
        assert_eq!(detail["peer_to"]["interval_us"].as_integer(), Some(100_000));
    }

    fn explore_device(reads: &[(&str, u32, Option<&str>)]) -> Device {
        let mut device = Device::new(1, None);
        device.tab = Tab::Explore;
        device.preferences.cip_reads = reads
            .iter()
            .map(|&(name, attribute, route)| SavedRead {
                name: name.to_owned(),
                path: ReadPath {
                    class: 1,
                    instance: 1,
                    attribute: Some(attribute),
                },
                route: route.map(|route| route.parse().unwrap()),
                selection: None,
                reply_bytes: None,
            })
            .collect();
        device
    }

    fn wait_for_explore(device: &mut Device) {
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while device.explorer.busy() && Instant::now() < deadline {
            device.explorer.poll();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!device.explorer.busy());
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode explicit-write-gui"]
    fn explore_requires_fresh_review_after_editing_a_staged_write() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[]);
        device.settings.input_instance = 154;
        let saved = device.snapshot();
        let enter = |device: &mut Device, events| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| device.show(ctx, &[]));
        };

        click(&mut device, &ctx, size, "Common attributes");
        click(&mut device, &ctx, size, "Assembly · Data");
        click(&mut device, &ctx, size, "Stage attribute write");
        click(&mut device, &ctx, size, "Send reviewed write");
        assert!(!device.explorer.busy());
        click(&mut device, &ctx, size, "Space-separated hex bytes");
        enter(&mut device, vec![egui::Event::Text("A5 16 2C".into())]);
        click(&mut device, &ctx, size, "Verify target identity");
        assert!(device.explorer.busy());
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Class 0x4 · Instance 0x9A · Attribute 0x3",
            "Loopback Adapter · identity 0:12:1:305419896",
            "3 bytes to send",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }

        click(&mut device, &ctx, size, "A5 16 2C");
        enter(
            &mut device,
            vec![
                egui::Event::Key {
                    key: egui::Key::End,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Text(" 93".into()),
            ],
        );
        click(&mut device, &ctx, size, "Send reviewed write");
        assert!(!device.explorer.busy());
        click(&mut device, &ctx, size, "Verify target identity");
        wait_for_explore(&mut device);
        assert!(
            draw(&mut device, &ctx, size)
                .iter()
                .any(|(text, _)| text == "4 bytes to send")
        );
        click(&mut device, &ctx, size, "Read back after write");
        click(&mut device, &ctx, size, "Send reviewed write");
        wait_for_explore(&mut device);
        assert!(
            draw(&mut device, &ctx, size)
                .iter()
                .any(|(text, _)| text == "Write acknowledged by target")
        );
        assert!(
            draw(&mut device, &ctx, size)
                .iter()
                .any(|(text, _)| text == "Readback matched the staged bytes")
        );
        click(&mut device, &ctx, size, "Attribute write result");
        assert!(
            draw(&mut device, &ctx, size)
                .iter()
                .any(|(text, _)| text == "Readback bytes")
        );
        assert_eq!(device.snapshot(), saved);
        assert!(device.connection.is_none());
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode explicit-write-gui"]
    fn explore_previews_typed_bytes_and_clears_review_on_format_change() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[]);
        device.settings.input_instance = 154;
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Common attributes");
        click(&mut device, &ctx, size, "Assembly · Data");
        click(&mut device, &ctx, size, "Stage attribute write");
        click(&mut device, &ctx, size, "Enter typed value");
        click(&mut device, &ctx, size, "Typed attribute value");
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events: vec![egui::Event::Text("2769693843".into())],
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| device.show(ctx, &[]));
        let label = |device: &mut Device, expected| {
            assert!(
                draw(device, &ctx, size)
                    .iter()
                    .any(|(text, _)| text == expected),
                "{expected}"
            );
        };
        label(&mut device, "Encoded value · 4 bytes");
        label(&mut device, "0000  93 2C 16 A5");
        click(&mut device, &ctx, size, "Verify target identity");
        wait_for_explore(&mut device);
        label(&mut device, "4 bytes to send");
        click(&mut device, &ctx, size, "Big endian");
        label(&mut device, "0000  A5 16 2C 93");
        click(&mut device, &ctx, size, "Send reviewed write");
        assert!(!device.explorer.busy());
        click(&mut device, &ctx, size, "Verify target identity");
        wait_for_explore(&mut device);
        click(&mut device, &ctx, size, "Read back after write");
        click(&mut device, &ctx, size, "Send reviewed write");
        wait_for_explore(&mut device);
        label(&mut device, "Readback matched the staged bytes");
        assert_eq!(device.snapshot(), saved);
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode explicit-write-gui-current"]
    fn explore_requires_fresh_review_after_editing_the_expected_current_value() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[]);
        device.settings.input_instance = 154;
        let saved = device.snapshot();
        let enter = |device: &mut Device, events| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| device.show(ctx, &[]));
        };

        click(&mut device, &ctx, size, "Common attributes");
        click(&mut device, &ctx, size, "Assembly · Data");
        click(&mut device, &ctx, size, "Stage attribute write");
        click(&mut device, &ctx, size, "Space-separated hex bytes");
        enter(&mut device, vec![egui::Event::Text("A5 16 2C 93".into())]);
        click(&mut device, &ctx, size, "Require current value");
        click(&mut device, &ctx, size, "Expected current value in hex");
        enter(&mut device, vec![egui::Event::Text("0x10 20 30".into())]);
        click(&mut device, &ctx, size, "Verify target identity");
        wait_for_explore(&mut device);
        assert!(
            draw(&mut device, &ctx, size)
                .iter()
                .any(|(text, _)| text == "Expected current bytes")
        );
        click(&mut device, &ctx, size, "0x10 20 30");
        enter(
            &mut device,
            vec![
                egui::Event::Key {
                    key: egui::Key::End,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Text(" 40".into()),
            ],
        );
        click(&mut device, &ctx, size, "Send reviewed write");
        assert!(!device.explorer.busy());
        click(&mut device, &ctx, size, "Verify target identity");
        wait_for_explore(&mut device);
        click(&mut device, &ctx, size, "Read back after write");
        click(&mut device, &ctx, size, "Send reviewed write");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Write acknowledged by target",
            "Current value matched the expected bytes",
            "Readback matched the staged bytes",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "Attribute write result");
        assert!(
            draw(&mut device, &ctx, size)
                .iter()
                .any(|(text, _)| text == "Current bytes before write")
        );
        assert_eq!(device.snapshot(), saved);
    }

    #[test]
    fn explore_saves_and_reopens_an_offline_write_draft() {
        use assembly_scanner::explicit::WriteDraft;

        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let path = crate::gui::tests::temporary("write-draft.toml");
        let enter = |device: &mut Device, text: &str| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events: vec![egui::Event::Text(text.into())],
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| device.show(ctx, &[]));
        };
        let mut device = explore_device(&[]);
        device.settings.input_instance = 154;
        click(&mut device, &ctx, size, "Common attributes");
        click(&mut device, &ctx, size, "Assembly · Data");
        click(&mut device, &ctx, size, "Stage attribute write");
        click(&mut device, &ctx, size, "Use Class 3");
        click(&mut device, &ctx, size, "Space-separated hex bytes");
        enter(&mut device, "A5 16 2C 93");
        click(&mut device, &ctx, size, "Require current value");
        click(&mut device, &ctx, size, "Expected current value in hex");
        enter(&mut device, "10 20 30 40");
        click(&mut device, &ctx, size, "Read back after write");
        click(&mut device, &ctx, size, "Save draft file");
        click(&mut device, &ctx, size, "Path to a write draft TOML");
        enter(&mut device, path.to_str().unwrap());
        click(&mut device, &ctx, size, "Save write draft");
        wait_for_explore(&mut device);

        let saved = WriteDraft::load(&path).unwrap();
        assert_eq!(saved.request.path.attribute, Some(3));
        assert_eq!(saved.request.value, [0xA5, 0x16, 0x2C, 0x93]);
        assert_eq!(
            saved.expected_current.as_deref(),
            Some([0x10, 0x20, 0x30, 0x40].as_slice())
        );
        assert_eq!(saved.class3_size.unwrap().bytes(), 504);
        assert!(saved.readback);

        click(&mut device, &ctx, size, "Cancel");
        device.device = "192.0.2.42".into();
        let profile = device.snapshot();
        click(&mut device, &ctx, size, "Write drafts");
        click(&mut device, &ctx, size, "Open write draft");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Review attribute write",
            "Adapter or bridge 127.0.0.1 · Local NIC 127.0.0.1",
            "A5 16 2C 93",
            "10 20 30 40",
            "Connection size",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "Send reviewed write");
        assert!(!device.explorer.busy());
        assert_eq!(device.snapshot(), profile);
        assert!(device.connection.is_none());
        fs::remove_file(path).unwrap();
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode class3-write-current-matches"]
    fn explore_reopens_saved_write_receipt_and_checks_the_recorded_endpoint() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[]);
        device.device = "127.0.0.7".into();
        device.local = "127.0.0.8".into();
        let directory = crate::gui::tests::temporary("saved-write-check");
        device.preferences.directory = directory.to_str().unwrap().into();
        let profile = device.snapshot();
        let path = crate::gui::tests::temporary("saved-workbench-write.json");
        let document = serde_json::json!({
            "adapter_or_bridge": "127.0.0.1",
            "local_ip": "127.0.0.1",
            "path": {"class": 4, "instance": 154, "attribute": 3},
            "service": "Set_Attribute_Single",
            "bytes": 4,
            "value_hex": "A5 16 2C 93",
            "class3_size": 504,
            "large_forward_open": false,
            "completed_utc": "2026-11-20T12:34:56Z",
            "result": {
                "outcome": "unconfirmed",
                "expected_identity": {"key": [0, 12, 1], "serial": 305419896},
                "error": "Invalid Class 3 reply data or sequence",
            }
        });
        let receipt = serde_json::to_vec(&document).unwrap();
        let text = std::str::from_utf8(&receipt).unwrap();
        settings_file::write_new(&path, text).unwrap();
        open_write_record(&mut device, &ctx, size, &path);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Recorded write outcome · Unconfirmed",
            "Completed 2026-11-20T12:34:56Z",
            "Adapter or bridge 127.0.0.1 · Local NIC 127.0.0.1",
            "Class 0x4 · Instance 0x9A · Attribute 0x3",
            "Class 3 · 504 bytes requested",
            "Reviewed identity 0:12:1:305419896",
            "0000  A5 16 2C 93",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        assert!(!labels.iter().any(|(text, _)| text == "Send reviewed write"));
        assert!(
            !labels
                .iter()
                .any(|(text, _)| text == "Save receipt check JSON")
        );
        click(&mut device, &ctx, size, "Check receipt current value");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Recorded write outcome · Unconfirmed",
            "Current value matches the staged bytes",
            "Current check Forward_Close · confirmed",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "Save receipt check JSON");
        wait_for_explore(&mut device);
        let exported = assert_saved_write_check(&directory, &labels, "2026-11-20T12:34:56Z");
        assert_eq!(device.snapshot(), profile);
        assert_eq!(fs::read(&path).unwrap(), receipt);
        assert!(device.connection.is_none());
        let exported_bytes = fs::read(&exported).unwrap();
        let check: serde_json::Value = serde_json::from_slice(&exported_bytes).unwrap();
        let checked_utc = check["result"]["checked_utc"].as_str().unwrap();
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let mut offline = explore_device(&[]);
        open_write_record(&mut offline, &ctx, size, &exported);
        let labels = draw(&mut offline, &ctx, size);
        for expected in [
            "Saved current-value check",
            "Recorded write outcome · Unconfirmed",
            "Completed 2026-11-20T12:34:56Z",
            "Current value matches the staged bytes",
            "Current check Forward_Close · confirmed",
            &format!("Checked {checked_utc}"),
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        assert!(
            !labels
                .iter()
                .any(|(text, _)| text == "Check receipt current value")
        );
        assert!(!offline.explorer.busy() && offline.connection.is_none());
        assert_eq!(fs::read(&exported).unwrap(), exported_bytes);
        fs::remove_file(path).unwrap();
        fs::remove_file(exported).unwrap();
        fs::remove_dir(directory).unwrap();
    }

    fn open_write_record(device: &mut Device, ctx: &egui::Context, size: egui::Vec2, path: &Path) {
        click(device, ctx, size, "Saved write receipts");
        click(device, ctx, size, "Path to a receipt or check JSON");
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events: vec![egui::Event::Text(path.to_str().unwrap().into())],
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| device.show(ctx, &[]));
        click(device, ctx, size, "Open receipt or check");
        wait_for_explore(device);
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode class3-write-inspect-gui"]
    fn explore_stages_inspected_bytes_and_rechecks_them_on_apply() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[]);
        device.settings.input_instance = 154;
        click(&mut device, &ctx, size, "Common attributes");
        click(&mut device, &ctx, size, "Assembly · Data");
        click(&mut device, &ctx, size, "Stage attribute write");
        click(&mut device, &ctx, size, "Use Class 3");
        click(&mut device, &ctx, size, "Space-separated hex bytes");
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events: vec![egui::Event::Text("A5 16 2C 93".into())],
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| device.show(ctx, &[]));
        click(&mut device, &ctx, size, "Require current value");
        click(&mut device, &ctx, size, "Read current from target");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Loopback Adapter · identity 0:12:1:305419896",
            "Inspection Forward_Close · confirmed",
            "10 20 30 40",
            "Expected current value in hex",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "Use as expected value");
        click(&mut device, &ctx, size, "Send reviewed write");
        assert!(!device.explorer.busy());
        click(&mut device, &ctx, size, "Verify target identity");
        wait_for_explore(&mut device);
        click(&mut device, &ctx, size, "Send reviewed write");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Write not sent · Current value check did not pass",
            "Current value differs from the expected bytes",
            "Forward_Close · confirmed",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "Attribute write result");
        let labels = draw(&mut device, &ctx, size);
        assert!(labels.iter().any(|(text, _)| text == "10 20 30 40"));
        assert!(labels.iter().any(|(text, _)| text == "10 20 30 41"));
        assert!(device.connection.is_none());
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode class3-write-gui"]
    fn explore_requires_fresh_review_when_switching_to_class3_write() {
        exercise_class3_write_receipt(true);
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode class3-write-gui-unconfirmed"]
    fn explore_saves_unconfirmed_write_receipt() {
        exercise_class3_write_receipt(false);
    }

    fn exercise_class3_write_receipt(acknowledged: bool) {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[]);
        device.settings.input_instance = 154;
        let directory = crate::gui::tests::temporary("write-receipt");
        let configured = directory.to_str().unwrap().to_owned();
        device.preferences.directory.clone_from(&configured);
        let saved = device.snapshot();
        let enter = |device: &mut Device, text: &str| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events: vec![egui::Event::Text(text.into())],
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| device.show(ctx, &[]));
        };

        click(&mut device, &ctx, size, "Common attributes");
        click(&mut device, &ctx, size, "Assembly · Data");
        click(&mut device, &ctx, size, "Stage attribute write");
        click(&mut device, &ctx, size, "Space-separated hex bytes");
        enter(&mut device, "A5 16 2C 93");
        click(&mut device, &ctx, size, "Require current value");
        click(&mut device, &ctx, size, "Expected current value in hex");
        enter(&mut device, "10 20 30 40");
        click(&mut device, &ctx, size, "Verify target identity");
        wait_for_explore(&mut device);
        click(&mut device, &ctx, size, "Use Class 3");
        click(&mut device, &ctx, size, "Send reviewed write");
        assert!(!device.explorer.busy());
        click(&mut device, &ctx, size, "Verify target identity");
        wait_for_explore(&mut device);
        click(&mut device, &ctx, size, "Read back after write");
        click(&mut device, &ctx, size, "Send reviewed write");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Current value matched the expected bytes",
            "Forward_Close · confirmed",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        let outcome = if acknowledged {
            "acknowledged"
        } else {
            "unconfirmed"
        };
        let label = if acknowledged {
            "Write acknowledged by target"
        } else {
            "Write outcome unconfirmed"
        };
        assert!(labels.iter().any(|(text, _)| text.starts_with(label)));
        click(&mut device, &ctx, size, "Attribute write result");
        click(&mut device, &ctx, size, "Save write receipt JSON");
        wait_for_explore(&mut device);

        let mut files = fs::read_dir(&directory).unwrap();
        let file = files.next().unwrap().unwrap().path();
        assert!(files.next().is_none());
        drop(files);
        assert!(
            file.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("attribute-write-")
        );
        let text = fs::read_to_string(&file).unwrap();
        let document: serde_json::Value = serde_json::from_str(&text).unwrap();
        let reopened = assembly_scanner::explicit::SavedWriteReceipt::load(&file).unwrap();
        assert_eq!(
            reopened.report_document()["value_hex"],
            document["value_hex"]
        );
        let timestamp = document["completed_utc"].as_str().unwrap();
        assert!(
            chrono::DateTime::parse_from_rfc3339(timestamp).is_ok() && timestamp.ends_with('Z')
        );
        assert_eq!(document["adapter_or_bridge"], "127.0.0.1");
        assert_eq!(
            document["path"],
            serde_json::json!({"class": 4, "instance": 154, "attribute": 3})
        );
        assert_eq!(document["value_hex"], "A5 16 2C 93");
        assert_eq!(document["expected_current_hex"], "10 20 30 40");
        assert_eq!(document["readback_requested"], true);
        assert_eq!(document["class3_size"], 504);
        let report = &document["result"];
        assert_eq!(report["expected_identity"]["serial"], 305419896);
        assert_eq!(report["observed_identity"]["serial"], 305419896);
        assert_eq!(report["outcome"], outcome);
        assert_eq!(report["current_value"]["outcome"], "matched");
        assert_eq!(report["forward_close"]["outcome"], "confirmed");
        if acknowledged {
            assert_eq!(
                report["readback"],
                serde_json::json!({"outcome": "matched", "data_hex": "A5 16 2C 93"})
            );
        } else {
            assert_eq!(report["readback"]["outcome"], "skipped");
            assert!(
                report["error"]
                    .as_str()
                    .unwrap()
                    .contains("data or sequence")
            );
            click(&mut device, &ctx, size, "Check current value");
            wait_for_explore(&mut device);
            let labels = draw(&mut device, &ctx, size);
            for expected in [
                "Current value matches the staged bytes",
                "Current check Forward_Close · confirmed",
            ] {
                assert!(
                    labels.iter().any(|(text, _)| text == expected),
                    "{expected}"
                );
            }
            assert!(labels.iter().any(|(text, _)| text.starts_with(label)));
            click(&mut device, &ctx, size, "Save current check JSON");
            wait_for_explore(&mut device);
            let exported = assert_saved_write_check(&directory, &labels, timestamp);
            assert_eq!(fs::read_to_string(&file).unwrap(), text);
            fs::remove_file(exported).unwrap();
        }

        device.preferences.directory = file.to_str().unwrap().to_owned();
        click(&mut device, &ctx, size, "Save write receipt JSON");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        assert!(labels.iter().any(|(text, _)| text.starts_with(label)));
        assert!(
            labels
                .iter()
                .any(|(text, _)| text.starts_with(&format!("{}: ", file.display())))
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), text);
        fs::remove_file(file).unwrap();
        fs::remove_dir(directory).unwrap();
        device.preferences.directory = configured;
        assert_eq!(device.snapshot(), saved);
        assert!(device.connection.is_none());
    }

    fn assert_saved_write_check(
        directory: &Path,
        labels: &[(String, egui::Rect)],
        completed_utc: &str,
    ) -> PathBuf {
        let mut files = fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("write-current-check-")
            });
        let path = files.next().unwrap();
        assert!(files.next().is_none());
        let report: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(report["completed_utc"], completed_utc);
        assert_eq!(report["original_write"]["outcome"], "unconfirmed");
        assert_eq!(report["value_hex"], "A5 16 2C 93");
        let result = &report["result"];
        let time = result["checked_utc"].as_str().unwrap();
        assert!(chrono::DateTime::parse_from_rfc3339(time).is_ok() && time.ends_with('Z'));
        assert!(
            labels
                .iter()
                .any(|(text, _)| text == &format!("Checked {time}"))
        );
        assert_eq!(result["identity_matches"], true);
        assert_eq!(result["observed_identity"]["serial"], 305419896);
        assert_eq!(
            result["comparison"],
            serde_json::json!({"outcome": "matched", "data_hex": "A5 16 2C 93"})
        );
        assert_eq!(result["forward_close"]["outcome"], "confirmed");
        path
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode class-info on localhost"]
    fn explore_browses_known_and_advertised_instance_attributes() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[
            ("Serial through bridge", 6, Some("1/3")),
            ("Serial direct", 6, None),
        ]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through bridge");
        click(&mut device, &ctx, size, "Read class info");
        wait_for_explore(&mut device);
        click(&mut device, &ctx, size, "Browse attributes");
        let labels = draw(&mut device, &ctx, size);
        assert!(
            labels
                .iter()
                .any(|(text, _)| text == "0x3 · Product code · Advertised")
        );
        click(&mut device, &ctx, size, "0x100 · Advertised");
        let labels = draw(&mut device, &ctx, size);
        for expected in ["0x100", "Attribute 0x100", "1/3"] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "Serial direct");
        click(&mut device, &ctx, size, "Browse attributes");
        let labels = draw(&mut device, &ctx, size);
        assert!(labels.iter().any(|(text, _)| text == "0x3 · Product code"));
        assert!(!labels.iter().any(|(text, _)| text == "0x100 · Advertised"));
        click(&mut device, &ctx, size, "0x3 · Product code");
        assert_eq!(device.snapshot(), saved);
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode class-info"]
    fn explore_reads_class_details_without_changing_the_saved_requests() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[("Serial through bridge", 6, Some("1/3"))]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through bridge");
        click(&mut device, &ctx, size, "Read class info");
        assert!(device.explorer.busy());
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Class 0x1 details",
            "Route 1/3",
            "Class revision · Reply",
            "Optional services · CIP rejection",
            "Maximum instance attribute ID · Reply",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(
            &mut device,
            &ctx,
            size,
            "Optional instance attributes · Reply",
        );
        let labels = draw(&mut device, &ctx, size);
        for expected in ["[0x0003, 0x0100]", "0000  02 00 03 00 00 01"] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        assert_eq!(device.snapshot(), saved);
        assert!(device.connection.is_none());
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode attribute-list-mixed on localhost"]
    fn explore_reads_a_routed_attribute_list_with_a_mixed_reply() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[("Serial through bridge", 6, Some("1/3"))]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through bridge");
        click(&mut device, &ctx, size, "Attribute list read");
        click(&mut device, &ctx, size, "1:2 2:2 4:2");
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events: vec![egui::Event::Text("1:2 0x100:1 6:4".into())],
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| device.show(ctx, &[]));
        click(&mut device, &ctx, size, "Read attribute list");
        assert!(device.explorer.busy());
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Route 1/3",
            "Attribute list status 0x0A",
            "Attribute 0x1 · Reply",
            "Attribute 0x100 · Status 0x14",
            "Attribute 0x6 · Reply",
            "Attribute list reply bytes",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        assert_eq!(device.snapshot(), saved);
        assert!(device.connection.is_none());
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode instance-list-gui on localhost"]
    fn explore_pages_through_a_routed_instance_list() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[("Vendor class through bridge", 6, Some("1/3"))]);
        device.preferences.cip_reads[0].path.class = 0x1234;
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Vendor class through bridge");
        click(&mut device, &ctx, size, "Find instances");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "CIP instances for class 0x1234",
            "Route 1/3",
            "Instance 300",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "Next instances");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Instances after 300",
            "End of instance list",
            "Instance 600",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "Instance 600");
        let labels = draw(&mut device, &ctx, size);
        assert!(
            labels
                .iter()
                .any(|(text, _)| text == "Instance 600 attributes")
        );
        assert_eq!(device.snapshot(), saved);
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode object-list on localhost"]
    fn explore_selects_a_class_from_a_routed_object_list() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[("Serial through bridge", 6, Some("1/3"))]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through bridge");
        click(&mut device, &ctx, size, "List objects");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Advertised CIP objects",
            "Route 1/3",
            "0x0004 · Assembly",
            "0x1234 · Class",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "0x1234 · Class");
        let labels = draw(&mut device, &ctx, size);
        for expected in ["0x1234", "Class revision", "1/3"] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        assert_eq!(device.snapshot(), saved);
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode list-identity-stream --address 127.0.0.2"]
    fn explore_discovers_an_adapter_over_tcp() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[]);
        device.device = "127.0.0.2".into();
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Discovery UDP");
        click(&mut device, &ctx, size, "TCP");
        click(&mut device, &ctx, size, "Discover");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "1 found on 127.0.0.1 via TCP · 0 invalid replies",
            "127.0.0.2 · TCP Loopback Adapter · vendor:type:product 1:12:1 · serial 12345678",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "Use adapter");
        assert_eq!(device.snapshot(), saved);
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode list-services-stream on localhost"]
    fn explore_lists_services_over_tcp() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "UDP");
        click(&mut device, &ctx, size, "TCP");
        click(&mut device, &ctx, size, "List services");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Transport TCP",
            "CIP over TCP · Yes",
            "Cyclic I/O over UDP · Yes",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        assert_eq!(device.snapshot(), saved);
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode list-services on localhost"]
    fn explore_lists_the_selected_endpoints_services() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "List services");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Advertised EtherNet/IP services",
            "Communications · Protocol version 1 · Flags 0x8120",
            "CIP over TCP · Yes",
            "Cyclic I/O over UDP · Yes",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "Unrecognized item · 0x9001");
        let labels = draw(&mut device, &ctx, size);
        assert!(labels.iter().any(|(text, _)| text == "A5 16 2C"));
        assert_eq!(device.snapshot(), saved);
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode profile-assemblies on localhost"]
    fn explore_checks_profile_sizes_through_the_configured_io_route() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[("Serial through other slot", 6, Some("1/7"))]);
        device.settings.io_route = "1/3".into();
        device.settings.input_instance = 101;
        device.settings.input_min_size = Some(3);
        device.settings.input_size = 6;
        device.settings.input_only = false;
        device.settings.output_instance = 254;
        device.settings.output_min_size = Some(1);
        device.settings.output_size = 3;
        device.settings.config_instance = Some(1);
        device.settings.config_size = 2;
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through other slot");
        click(&mut device, &ctx, size, "Check profile assembly sizes");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Profile assembly size check",
            "Cyclic I/O route 1/3",
            "3–6",
            "Within range",
            "Size mismatch",
            "Unavailable",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "Assembly size replies");
        let labels = draw(&mut device, &ctx, size);
        assert!(
            labels
                .iter()
                .any(|(text, _)| text == "Assembly 1 declared size · CIP rejection")
        );
        assert_eq!(device.snapshot(), saved);
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode assembly-info on localhost"]
    fn explore_shows_a_routed_assembly_size_mismatch() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[("Serial through bridge", 6, Some("1/3"))]);
        device.settings.input_instance = 101;
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through bridge");
        click(&mut device, &ctx, size, "Common attributes");
        click(&mut device, &ctx, size, "Assembly · Data");
        click(&mut device, &ctx, size, "Read assembly info");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Assembly instance 101 · Size mismatch",
            "Route 1/3",
            "Declared size · Reply",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "Assembly data · Reply");
        let labels = draw(&mut device, &ctx, size);
        for expected in ["3 bytes", "0000  A5 16 2C"] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        assert_eq!(device.snapshot(), saved);
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode time-sync-optional on localhost"]
    fn explore_reads_cip_sync_from_the_selected_route() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1250.0);
        let mut device = explore_device(&[("Serial through bridge", 6, Some("1/3"))]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through bridge");
        click(&mut device, &ctx, size, "Network objects");
        click(&mut device, &ctx, size, "CIP Sync · Clock status");
        click(&mut device, &ctx, size, "Read clock status");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "CIP Sync instance 1 · Reported synchronized",
            "Route 1/3",
            "Maximum offset from master · CIP rejection",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "Grandmaster clock · Reply");
        let labels = draw(&mut device, &ctx, size);
        assert!(
            labels
                .iter()
                .any(|(text, _)| text.starts_with("02:11:22:FF:FE:33:44:55"))
        );
        assert_eq!(device.snapshot(), saved);
        assert!(device.connection.is_none());
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode dlr-paged-short on localhost"]
    fn explore_combines_dlr_pages_through_the_selected_route() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1400.0);
        let mut device = explore_device(&[("Serial through bridge", 6, Some("1/3"))]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through bridge");
        click(&mut device, &ctx, size, "Network objects");
        click(&mut device, &ctx, size, "Device Level Ring · Status");
        click(&mut device, &ctx, size, "Read participants in pages");
        click(&mut device, &ctx, size, "Read ring participants");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Route 1/3",
            "Get_Member pages requested · 3",
            "Count before 70 · Returned 70 · Count after 71",
            "Reported count changed during the read.",
            "192.0.2.2",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "Participant replies");
        let labels = draw(&mut device, &ctx, size);
        assert!(labels.iter().any(|(text, _)| text == "Get_Member 46–70"));
        assert_eq!(device.snapshot(), saved);
        assert!(device.connection.is_none());
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode dlr-participants-changed on localhost"]
    fn explore_keeps_routed_dlr_participants_when_the_count_changes() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1250.0);
        let mut device = explore_device(&[("Serial through bridge", 6, Some("1/3"))]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through bridge");
        click(&mut device, &ctx, size, "Network objects");
        click(&mut device, &ctx, size, "Device Level Ring · Status");
        click(&mut device, &ctx, size, "Read ring participants");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Ring participants · Instance 1",
            "Route 1/3",
            "Count before 2 · Returned 3 · Count after 4",
            "Reported count changed during the read.",
            "198.51.100.70",
            "02:11:22:33:44:03",
            "192.0.2.4",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "Participant replies");
        let labels = draw(&mut device, &ctx, size);
        assert!(
            labels
                .iter()
                .any(|(text, _)| text == "Ring participant count after · Reply")
        );
        assert_eq!(device.snapshot(), saved);
        assert!(device.connection.is_none());
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode dlr-info-optional on localhost"]
    fn explore_reads_ring_fault_and_supervisor_details_through_a_route() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1250.0);
        let mut device = explore_device(&[("Serial through bridge", 6, Some("1/3"))]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through bridge");
        click(&mut device, &ctx, size, "Network objects");
        click(&mut device, &ctx, size, "Device Level Ring · Status");
        click(&mut device, &ctx, size, "Include supervisor details");
        click(&mut device, &ctx, size, "Read ring status");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Device Level Ring instance 1 · Ring fault",
            "Route 1/3",
            "Ring fault count · Reply",
            "Last active node on port 2 · CIP rejection",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "Active supervisor address · Reply");
        let labels = draw(&mut device, &ctx, size);
        assert!(
            labels
                .iter()
                .any(|(text, _)| text == "192.0.2.5 · 02:11:22:33:44:55")
        );
        assert_eq!(device.snapshot(), saved);
        assert!(device.connection.is_none());
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode parameter-group-all-gui on localhost"]
    fn explore_reads_complete_parameter_group_then_selects_a_member() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1500.0);
        let mut device = explore_device(&[("Serial through bridge", 6, Some("1/3"))]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through bridge");
        click(&mut device, &ctx, size, "Common attributes");
        click(&mut device, &ctx, size, "Parameter group");
        click(&mut device, &ctx, size, "Read all in one request");
        click(&mut device, &ctx, size, "Read parameter group");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Parameter group 1",
            "DriveA",
            "3 reported members",
            "Get_Attributes_All",
            "Route 1/3",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        assert!(!labels.iter().any(|(text, _)| text == "Next members"));
        click(&mut device, &ctx, size, "2 · Parameter 257");
        click(&mut device, &ctx, size, "Read parameter info");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        assert!(
            labels
                .iter()
                .any(|(text, _)| text == "Parameter instance 257")
        );
        assert!(labels.iter().any(|(text, _)| text == "Value · -42"));
        assert_eq!(device.snapshot(), saved);
        assert!(device.connection.is_none());
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode parameter-group-gui on localhost"]
    fn explore_pages_parameter_group_and_reads_a_member() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1500.0);
        let mut device = explore_device(&[("Serial through bridge", 6, Some("1/3"))]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through bridge");
        click(&mut device, &ctx, size, "Common attributes");
        click(&mut device, &ctx, size, "Parameter group");
        click(&mut device, &ctx, size, "Read parameter group");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Parameter group 1",
            "Setup",
            "35 reported members",
            "1 · Parameter 101",
            "Route 1/3",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "Next members");
        wait_for_explore(&mut device);
        click(&mut device, &ctx, size, "33 · Parameter 257");
        click(&mut device, &ctx, size, "Read parameter info");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        assert!(
            labels
                .iter()
                .any(|(text, _)| text == "Parameter instance 257")
        );
        assert!(labels.iter().any(|(text, _)| text == "Value · -42"));
        assert_eq!(device.snapshot(), saved);
        assert!(device.connection.is_none());
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode parameter-info-scaling-gui on localhost"]
    fn explore_reads_scaling_and_opens_its_linked_parameter() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1500.0);
        let mut device = explore_device(&[("Serial through bridge", 6, Some("1/3"))]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through bridge");
        click(&mut device, &ctx, size, "Common attributes");
        click(&mut device, &ctx, size, "Parameter · Value");
        click(&mut device, &ctx, size, "Include scaling metadata");
        click(&mut device, &ctx, size, "Read parameter info");
        wait_for_explore(&mut device);
        click(&mut device, &ctx, size, "Parameter scaling");
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Value · -42",
            "Offset word · 0xFFF6",
            "Multiplier source · Parameter 300",
            "Route 1/3",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "Multiplier source · Parameter 300");
        assert!(!device.explorer.busy());
        click(&mut device, &ctx, size, "Read parameter info");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        assert!(
            labels
                .iter()
                .any(|(text, _)| text == "Parameter instance 300")
        );
        assert!(labels.iter().any(|(text, _)| text == "Value · 17"));
        assert_eq!(device.snapshot(), saved);
        assert!(device.connection.is_none());
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode parameter-info-stub on localhost"]
    fn explore_reads_parameter_metadata_and_value_over_a_route() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1200.0);
        let mut device = explore_device(&[("Serial through bridge", 6, Some("1/3"))]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through bridge");
        click(&mut device, &ctx, size, "Common attributes");
        click(&mut device, &ctx, size, "Parameter · Value");
        click(&mut device, &ctx, size, "Read parameter info");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Parameter instance 1",
            "Value · -42",
            "Route 1/3",
            "Name · CIP rejection",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        assert_eq!(device.snapshot(), saved);
        assert!(device.connection.is_none());
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode qos-info-optional on localhost"]
    fn explore_reads_qos_settings_over_a_route() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[("Serial through bridge", 6, Some("1/3"))]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through bridge");
        click(&mut device, &ctx, size, "Network objects");
        click(
            &mut device,
            &ctx,
            size,
            "Quality of Service · Explicit DSCP",
        );
        click(&mut device, &ctx, size, "Read QoS settings");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Quality of Service instance 1",
            "Route 1/3",
            "802.1Q tag enable · CIP rejection",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "Urgent DSCP · Reply");
        let labels = draw(&mut device, &ctx, size);
        assert!(labels.iter().any(|(text, _)| text == "63"));
        assert_eq!(device.snapshot(), saved);
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode manager-info-optional on localhost"]
    fn explore_reads_connection_manager_counters_over_a_route() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[("Serial through bridge", 6, Some("1/3"))]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through bridge");
        click(&mut device, &ctx, size, "Connection Manager");
        click(&mut device, &ctx, size, "Read connection counters");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Connection Manager instance 1",
            "Route 1/3",
            "Open resource rejects · CIP rejection",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "Open requests · Reply");
        let labels = draw(&mut device, &ctx, size);
        assert!(labels.iter().any(|(text, _)| text == "65535"));
        assert_eq!(device.snapshot(), saved);
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode link-info-optional on localhost"]
    fn explore_reads_ethernet_link_diagnostics_over_a_route() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[("Serial through bridge", 6, Some("1/3"))]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through bridge");
        click(&mut device, &ctx, size, "Network objects");
        click(&mut device, &ctx, size, "Ethernet Link · Speed");
        click(&mut device, &ctx, size, "Read link info");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Ethernet Link instance 1",
            "Route 1/3",
            "Media counters · CIP rejection",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "Interface flags · Reply");
        let labels = draw(&mut device, &ctx, size);
        assert!(
            labels
                .iter()
                .any(|(text, _)| text.contains("Link up, full duplex"))
        );
        assert_eq!(device.snapshot(), saved);
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode link-info-details-optional on localhost"]
    fn explore_reads_ethernet_port_details_through_the_selected_route() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[("Serial through bridge", 6, Some("1/3"))]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through bridge");
        click(&mut device, &ctx, size, "Network objects");
        click(&mut device, &ctx, size, "Ethernet Link · Speed");
        click(
            &mut device,
            &ctx,
            size,
            "Include port settings and capabilities",
        );
        click(&mut device, &ctx, size, "Read link info");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Route 1/3",
            "Ethernet Link instance 1 · Port 1",
            "Administrative state · CIP rejection",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        let (_, row) = labels
            .iter()
            .find(|(text, _)| text == "Media counters · Reply")
            .unwrap();
        let scroll_to_end = |device: &mut Device| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events: vec![
                    egui::Event::PointerMoved(row.center()),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, -240.0),
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| device.show(ctx, &[]));
            for _ in 0..8 {
                draw(device, &ctx, size);
            }
        };
        scroll_to_end(&mut device);
        click(&mut device, &ctx, size, "Interface capabilities · Reply");
        scroll_to_end(&mut device);
        let labels = draw(&mut device, &ctx, size);
        assert!(
            labels
                .iter()
                .any(|(text, _)| text.contains("1000 Mb/s full duplex"))
        );
        assert_eq!(device.snapshot(), saved);
        assert!(device.connection.is_none());
    }

    #[test]
    #[ignore = "requires file-upload-gui fixture and EIP_DEVICE_FILE_TEST_DIRECTORY"]
    fn explore_retrieves_verifies_and_saves_the_selected_file() {
        let output = PathBuf::from(std::env::var_os("EIP_DEVICE_FILE_TEST_DIRECTORY").unwrap());
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1450.0);
        let mut device = explore_device(&[("Serial through bridge", 6, Some("1/3"))]);
        device.preferences.directory = output.to_string_lossy().into_owned();
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through bridge");
        click(&mut device, &ctx, size, "Common attributes");
        click(&mut device, &ctx, size, "Device file directory");
        click(&mut device, &ctx, size, "List device files");
        wait_for_explore(&mut device);
        click(&mut device, &ctx, size, "Instance 200 · Scale.eds");
        click(&mut device, &ctx, size, "Read file metadata");
        wait_for_explore(&mut device);
        click(&mut device, &ctx, size, "Retrieve device file");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        assert!(
            labels
                .iter()
                .any(|(text, _)| text.contains("verified bytes · Checksum"))
        );
        assert!(std::fs::read_dir(&output).unwrap().next().is_none());
        click(&mut device, &ctx, size, "Save verified file");
        wait_for_explore(&mut device);
        let path = std::fs::read_dir(&output)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(
            path.extension().and_then(|value| value.to_str()),
            Some("bin")
        );
        assert!(std::fs::read(&path).unwrap().starts_with(&[0x1f, 0x8b]));
        assert_eq!(device.snapshot(), saved);
        click(&mut device, &ctx, size, "Device");
        device.eds_path = path.to_string_lossy().into_owned();
        click(&mut device, &ctx, size, "Import");
        assert!(device.error.is_none(), "{:?}", device.error);
        let selected = &device.profiles[device.selected.unwrap()];
        assert_eq!(selected.id, "Connection1");
        assert_eq!(selected.name, "Loopback Input Only");
        assert_eq!(device.settings.input_instance, 101);
        assert!(device.connection.is_none());
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode file-info-gui on localhost"]
    fn explore_selects_and_reads_device_file_metadata() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1400.0);
        let mut device = explore_device(&[("Serial through bridge", 6, Some("1/3"))]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through bridge");
        click(&mut device, &ctx, size, "Common attributes");
        click(&mut device, &ctx, size, "Device file directory");
        click(&mut device, &ctx, size, "List device files");
        wait_for_explore(&mut device);
        click(&mut device, &ctx, size, "Instance 200 · Scale.eds");
        click(&mut device, &ctx, size, "Read file metadata");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "File metadata · Instance 200",
            "Route 1/3",
            "Instance 200 · Scale.eds",
            "File size · Reply",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "File size · Reply");
        let labels = draw(&mut device, &ctx, size);
        assert!(labels.iter().any(|(text, _)| text == "70123 bytes"));
        assert_eq!(device.snapshot(), saved);
        assert!(device.connection.is_none());
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode lldp-info-routed on localhost"]
    fn explore_reads_lldp_settings_for_the_selected_route() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1250.0);
        let mut device = explore_device(&[("Serial through bridge", 6, Some("1/3"))]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through bridge");
        click(&mut device, &ctx, size, "Network objects");
        click(&mut device, &ctx, size, "LLDP settings");
        click(&mut device, &ctx, size, "Read LLDP settings");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "LLDP settings · Instance 1 · Globally disabled",
            "Route 1/3",
            "Time since datastore change · CIP rejection",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "LLDP enable · Reply");
        let labels = draw(&mut device, &ctx, size);
        assert!(
            labels
                .iter()
                .any(|(text, _)| text.contains("Tx configured on link instances 1, 2, 4, 8"))
        );
        assert_eq!(device.snapshot(), saved);
        assert!(device.connection.is_none());
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode lldp-neighbor-gui on localhost"]
    fn explore_selects_and_reads_an_lldp_neighbor_through_a_route() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1250.0);
        let mut device = explore_device(&[("Serial through bridge", 6, Some("1/3"))]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through bridge");
        click(&mut device, &ctx, size, "Network objects");
        click(&mut device, &ctx, size, "LLDP neighbors");
        click(&mut device, &ctx, size, "Find instances");
        wait_for_explore(&mut device);
        click(&mut device, &ctx, size, "Instance 300");
        click(&mut device, &ctx, size, "Read LLDP neighbor");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "LLDP neighbor 300 · Lab-Switch Port 4",
            "Route 1/3",
            "Local Ethernet Link instance · Reply",
            "Neighbor MAC address · Reply",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "Neighbor MAC address · Reply");
        let labels = draw(&mut device, &ctx, size);
        assert!(
            labels
                .iter()
                .any(|(text, _)| text.contains("02:14:6B:34:12:04"))
        );
        assert_eq!(device.snapshot(), saved);
        assert!(device.connection.is_none());
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode tcpip-info-optional on localhost"]
    fn explore_inspects_a_routed_tcpip_interface_without_changing_saved_requests() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[("Serial through bridge", 6, Some("1/3"))]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through bridge");
        click(&mut device, &ctx, size, "Network objects");
        click(&mut device, &ctx, size, "TCP/IP Interface · Status");
        click(&mut device, &ctx, size, "Read interface info");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "TCP/IP Interface instance 1",
            "Route 1/3",
            "Interface configuration · Reply",
            "Host name · CIP rejection",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "Interface configuration · Reply");
        let labels = draw(&mut device, &ctx, size);
        assert!(labels.iter().any(|(text, _)| {
            text.starts_with("IP 192.0.2.10, Mask 255.255.255.0, Gateway 192.0.2.1")
        }));
        assert_eq!(device.snapshot(), saved);
    }

    #[test]
    #[ignore = "requires the pinned Windows OpENer loopback adapter on 127.0.0.2"]
    fn diagnostics_looks_up_the_active_connection_across_generations() {
        use crate::gui::tests::poll_until;

        let profile = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/opener-loopback.toml");
        let (settings, _) = settings_file::load_profile(&profile).unwrap();
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = Device::new(1, None);
        let mut last_triad = None;
        for generation in 1..=2 {
            device.settings = settings.clone();
            device.device = settings.device_ip.to_string();
            device.local = settings.local_ip.to_string();
            device.connect(&[]);
            poll_until(&mut device, |device| device.status.valid >= 2);
            assert_eq!(device.generation, generation);
            let triad = device.status.forward_open_triad.unwrap();
            assert_ne!(Some(triad), last_triad);
            last_triad = Some(triad);
            let cyclic = device.status.cyclic_io.unwrap();
            let accepted = device.status.valid;

            // Stage a different endpoint and route after opening. The read must use the active settings.
            device.device = "127.0.0.3".into();
            device.settings.io_route = "1/42".into();
            let saved = device.snapshot();
            device.tab = Tab::Diagnostics;
            if generation == 1 {
                click(&mut device, &ctx, size, "Adapter connection record");
            }
            let labels = draw(&mut device, &ctx, size);
            assert!(
                !labels
                    .iter()
                    .any(|(text, _)| text == "Connection reply bytes")
            );
            assert!(
                labels
                    .iter()
                    .any(|(text, _)| text == &format!("Forward_Open selector {triad}"))
            );
            click(&mut device, &ctx, size, "Read active connection record");
            wait_for_explore(&mut device);
            let labels = draw(&mut device, &ctx, size);
            let input_id = format!(
                "Originator ID 0x{:08X} · Target ID 0x{:08X}",
                cyclic.to_connection_id, cyclic.to_connection_id
            );
            assert!(labels.iter().any(|(text, _)| text == &input_id));
            assert!(
                labels
                    .iter()
                    .any(|(text, _)| text == "Connection reply bytes")
            );
            assert_eq!(device.snapshot(), saved);
            poll_until(&mut device, |device| device.status.valid > accepted);
            device.disconnect();
            poll_until(&mut device, |device| !device.link_busy());
            assert!(device.status.forward_close.as_ref().unwrap().is_confirmed());
            assert_eq!(device.status.forward_open_triad, Some(triad));
        }
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode connection-data on localhost"]
    fn explore_finds_connection_data_by_triad_over_a_route() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[("Serial through bridge", 6, Some("1/3"))]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through bridge");
        click(&mut device, &ctx, size, "Connection Manager");
        click(&mut device, &ctx, size, "Connection data");
        click(
            &mut device,
            &ctx,
            size,
            "Number or serial:vendor:originator-serial",
        );
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events: vec![egui::Event::Text("0xABCD:1:0x12345678".into())],
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| device.show(ctx, &[]));
        click(&mut device, &ctx, size, "Read connection data");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Route 1/3",
            "Connection 4660 · State 0x0003",
            "O→T · Reported RPI 8000 µs · API 8100 µs · Timeout multiplier code 3",
            "T→O · Reported RPI 1000 µs · API 2000 µs · Timeout multiplier code 4",
            "Connection reply bytes",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        assert_eq!(device.snapshot(), saved);
        assert!(device.connection.is_none());
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode acd-info-probe on localhost"]
    fn explore_reads_address_conflict_evidence_over_a_route() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[("Serial through bridge", 6, Some("1/3"))]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through bridge");
        click(&mut device, &ctx, size, "Network objects");
        click(&mut device, &ctx, size, "TCP/IP Interface · Status");
        click(&mut device, &ctx, size, "Read address conflicts");
        wait_for_explore(&mut device);
        click(&mut device, &ctx, size, "Last address conflict · Reply");
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Route 1/3",
            "Address conflicts · TCP/IP Interface instance 1",
            "ACD supported Yes · Enabled Yes",
            "Conflict flag Yes · Fault flag Yes",
            "IPv4 probing · Remote MAC 02:12:34:56:78:9A · ARP sender 0.0.0.0 · Target 198.51.100.37",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        assert_eq!(device.snapshot(), saved);
        assert!(device.connection.is_none());
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode tcpip-info-diagnostics-optional on localhost"]
    fn explore_reads_multicast_and_session_diagnostics_over_a_route() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[("Serial through bridge", 6, Some("1/3"))]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through bridge");
        click(&mut device, &ctx, size, "Network objects");
        click(&mut device, &ctx, size, "TCP/IP Interface · Status");
        click(
            &mut device,
            &ctx,
            size,
            "Include multicast and session settings",
        );
        click(&mut device, &ctx, size, "Read interface info");
        wait_for_explore(&mut device);
        click(
            &mut device,
            &ctx,
            size,
            "Multicast address allocation · Reply",
        );
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Route 1/3",
            "Multicast settings pending",
            "Multicast TTL · Reply",
            "Configured allocation · Address count 32 · Start 239.193.9.18",
            "Encapsulation inactivity timeout · CIP rejection",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        assert_eq!(device.snapshot(), saved);
        assert!(device.connection.is_none());
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode port-info-optional on localhost"]
    fn explore_inspects_a_routed_port_without_changing_saved_requests() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[("Serial through bridge", 6, Some("1/3"))]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Serial through bridge");
        click(&mut device, &ctx, size, "Port Object");
        click(&mut device, &ctx, size, "Port instance");
        click(&mut device, &ctx, size, "Read port info");
        wait_for_explore(&mut device);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Port Object instance 1",
            "Route 1/3",
            "Port number · Reply",
            "Routing capabilities · CIP rejection",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "Port and node address · Reply");
        let labels = draw(&mut device, &ctx, size);
        for expected in ["300/hex:0080FE", "0000  1F 03 2C 01 00 80 FE 00"] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        assert_eq!(device.snapshot(), saved);
        assert!(device.connection.is_none());
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode saved-reads on localhost"]
    fn runs_and_displays_saved_reads_from_explore_headlessly() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[
            ("Product name", 7, None),
            ("Unavailable route", 6, Some("1/7")),
            ("Serial", 6, Some("1/3")),
            ("Peer closes", 126, None),
            ("Later", 4, None),
        ]);
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Read all saved");
        wait_for_explore(&mut device);
        click(&mut device, &ctx, size, "Saved read results");
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Product name · Reply",
            "Unavailable route · CIP rejection",
            "Serial · Reply",
            "Peer closes · Exchange failed",
            "Later · Not attempted",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "Serial · Reply");
        let labels = draw(&mut device, &ctx, size);
        for expected in ["Route 1/3", "0x12345678", "0000  78 56 34 12"] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        device.preferences.directory.clear();
        click(&mut device, &ctx, size, "Save JSON");
        wait_for_explore(&mut device);
        assert!(
            draw(&mut device, &ctx, size)
                .iter()
                .any(|(text, _)| text == "Set an output directory in Logging")
        );

        let folder = super::super::tests::temporary("saved-read-reports");
        device.preferences.directory = folder.display().to_string();
        for _ in 0..2 {
            click(&mut device, &ctx, size, "Save JSON");
            wait_for_explore(&mut device);
        }
        let reports = fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect::<Vec<_>>();
        assert_eq!(reports.len(), 2);
        let first = fs::read(&reports[0]).unwrap();
        assert_eq!(fs::read(&reports[1]).unwrap(), first);
        let report: serde_json::Value = serde_json::from_slice(&first).unwrap();
        assert_eq!(report["adapter_or_bridge"], "127.0.0.1");
        assert_eq!(report["results"][1]["extended_status"][0], 0x0311);
        assert_eq!(report["results"][2]["data_hex"], "78 56 34 12");
        assert_eq!(report["results"][2]["decoded"], "0x12345678");
        assert_eq!(report["results"][3]["status"], "exchange_failed");
        assert_eq!(report["results"][4]["status"], "not_attempted");
        for report in reports {
            assert!(
                report
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("saved-reads-")
            );
            assert_eq!(report.extension().unwrap(), "json");
            fs::remove_file(report).unwrap();
        }
        fs::remove_dir(folder).unwrap();
        assert!(device.connection.is_none());
    }

    #[test]
    fn explore_blocks_mixed_routes_in_class3() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(900.0, 860.0);
        let mut device = explore_device(&[("Serial", 6, Some("1/3")), ("Name", 7, Some("1/4"))]);
        let saved = device.snapshot();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Unconnected sequential");
        let choices = draw(&mut device, &ctx, size);
        for label in [
            "Unconnected Multiple Service Packet",
            "Class 3 sequential",
            "Class 3 Multiple Service Packet",
        ] {
            assert!(choices.iter().any(|(text, _)| text == label), "{label}");
        }
        click(&mut device, &ctx, size, "Class 3 sequential");
        let labels = draw(&mut device, &ctx, size);
        assert!(labels.iter().any(|(text, _)| text
            == "Class 3 connected mode requires one shared route or all direct reads. Choose Unconnected sequential to run this list."));
        click(&mut device, &ctx, size, "Read all saved");
        assert!(!device.explorer.busy());
        assert_eq!(device.snapshot(), saved);
    }

    #[test]
    fn explore_previews_packet_groups_and_blocks_an_oversized_read_offline() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device =
            explore_device(&[("Name", 7, None), ("Serial", 6, None), ("Vendor", 1, None)]);
        for read in &mut device.preferences.cip_reads {
            read.reply_bytes = Some(240);
        }
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Unconnected sequential");
        click(&mut device, &ctx, size, "Class 3 Multiple Service Packet");
        click(&mut device, &ctx, size, "Packet plan (2)");
        let labels = draw(&mut device, &ctx, size);
        for expected in ["1–2", "3–3", "498", "252"] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }

        device.preferences.cip_reads[0].reply_bytes = Some(491);
        let labels = draw(&mut device, &ctx, size);
        assert!(
            labels
                .iter()
                .any(|(text, _)| text.contains("503 estimated CIP reply bytes"))
        );
        click(&mut device, &ctx, size, "Read all saved");
        assert!(!device.explorer.busy() && device.connection.is_none());
    }

    fn explore_connected_packet(
        adapter: &str,
        route: Option<&str>,
        class3_size: u16,
        reply_size: Option<u16>,
    ) -> (Device, egui::Context, egui::Vec2) {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[
            ("Product name", 7, route),
            ("Unsupported attribute", 127, route),
            ("Serial", 6, route),
        ]);
        device.device = adapter.into();
        device.preferences.cip_class3_size = class3_size.try_into().unwrap();
        device.preferences.cip_class3_reply_size = reply_size.map(|size| size.try_into().unwrap());
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Unconnected sequential");
        click(&mut device, &ctx, size, "Class 3 Multiple Service Packet");
        click(&mut device, &ctx, size, "Read all saved");
        assert!(device.explorer.busy());
        wait_for_explore(&mut device);
        click(&mut device, &ctx, size, "Saved read results");
        (device, ctx, size)
    }

    fn save_explore_report(
        device: &mut Device,
        ctx: &egui::Context,
        size: egui::Vec2,
    ) -> serde_json::Value {
        let directory = super::super::tests::temporary("saved-read-report");
        device.preferences.directory = directory.display().to_string();
        click(device, ctx, size, "Save JSON");
        wait_for_explore(device);
        let files = fs::read_dir(&directory).unwrap().collect::<Vec<_>>();
        assert_eq!(files.len(), 1);
        let path = files.into_iter().next().unwrap().unwrap().path();
        let report = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        fs::remove_file(path).unwrap();
        fs::remove_dir(directory).unwrap();
        assert!(!device.explorer.busy() && device.connection.is_none());
        report
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode multiple-service"]
    fn explore_runs_a_multiple_service_packet_on_one_route() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[
            ("Name", 7, Some("1/3")),
            ("Unsupported", 127, Some("1/03")),
            ("Serial", 6, Some("1/3")),
        ]);
        device.preferences.cip_unconnected_packet_limit = 42.try_into().unwrap();
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Unconnected sequential");
        click(
            &mut device,
            &ctx,
            size,
            "Unconnected Multiple Service Packet",
        );
        let labels = draw(&mut device, &ctx, size);
        assert!(
            labels
                .iter()
                .any(|(text, _)| text == "Unconnected CIP packet limit")
        );
        assert!(labels.iter().any(|(text, _)| text == "Packet plan (2)"));
        click(&mut device, &ctx, size, "Read all saved");
        assert!(device.explorer.busy());
        wait_for_explore(&mut device);
        click(&mut device, &ctx, size, "Saved read results");
        click(&mut device, &ctx, size, "Packet sizes");
        let labels = draw(&mut device, &ctx, size);
        for expected in ["Observed reply bytes", "37", "16"] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        let report = save_explore_report(&mut device, &ctx, size);
        assert_eq!(report["packet_exchanges"][0]["reply_bytes"], 37);
        assert_eq!(report["packet_exchanges"][1]["reply_bytes"], 16);
        let replies = report["results"].as_array().unwrap();
        assert_eq!(replies.len(), 3);
        assert!(replies.iter().all(|reply| reply["route"] == "1/3"
            && reply["bridge"] == "127.0.0.1"
            && reply["reply_from"] == "target"));
        assert_eq!(replies[0]["decoded"], "Loopback Adapter");
        assert_eq!(replies[1]["extended_status"][0], 0x0302);
        assert_eq!(replies[2]["decoded"], "0x12345678");
        assert_eq!(report["unconnected_packet_limit"], 42);
        assert!(report.get("forward_close").is_none());
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode multiple-service-split-router"]
    fn explore_splits_saved_reads_after_a_router_size_rejection() {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1240.0, 1100.0);
        let mut device = explore_device(&[
            ("Name", 7, Some("1/3")),
            ("Serial", 6, Some("1/3")),
            ("Vendor", 1, Some("1/3")),
        ]);
        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Unconnected sequential");
        click(
            &mut device,
            &ctx,
            size,
            "Unconnected Multiple Service Packet",
        );
        click(
            &mut device,
            &ctx,
            size,
            "Split on CIP packet size rejection",
        );
        assert!(device.preferences.cip_split_on_size_rejection);
        click(&mut device, &ctx, size, "Read all saved");
        wait_for_explore(&mut device);
        click(&mut device, &ctx, size, "Saved read results");
        click(&mut device, &ctx, size, "Packet sizes");
        assert!(
            draw(&mut device, &ctx, size)
                .iter()
                .any(|(text, _)| text == "Split · CIP 0x1B · router")
        );
        let report = save_explore_report(&mut device, &ctx, size);
        assert_eq!(report["results"].as_array().unwrap().len(), 3);
        assert_eq!(report["packet_exchanges"].as_array().unwrap().len(), 3);
        assert_eq!(
            report["packet_exchanges"][0]["split_rejection"]["general_status"],
            0x1B
        );
        assert!(report.get("packet_error").is_none());
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode class3-packet-close-reject"]
    fn explore_displays_connected_packet_results_and_rejected_close() {
        let (mut device, ctx, size) = explore_connected_packet("127.0.0.1", None, 504, None);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Product name · Reply",
            "Unsupported attribute · CIP rejection",
            "Serial · Reply",
            "Forward_Close · rejected (CIP general 0x01, extended 0x0107)",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        let report = save_explore_report(&mut device, &ctx, size);
        assert_eq!(report["results"][1]["extended_status"][0], 0x0302);
        assert_eq!(report["results"][2]["decoded"], "0x12345678");
        assert_eq!(report["forward_close"]["outcome"], "rejected");
        assert!(report.get("packet_error").is_none());
    }

    #[test]
    #[ignore = "requires the pinned OpENer adapter on localhost"]
    fn explore_displays_connected_packet_rejection_and_confirmed_close() {
        let (mut device, ctx, size) = explore_connected_packet("127.0.0.2", None, 504, None);
        let labels = draw(&mut device, &ctx, size);
        assert!(
            labels
                .iter()
                .any(|(text, _)| text.starts_with("Multiple Service Packet failed"))
        );
        assert!(
            labels
                .iter()
                .any(|(text, _)| text == "Forward_Close · confirmed")
        );
        let report = save_explore_report(&mut device, &ctx, size);
        assert_eq!(report["results"], serde_json::json!([]));
        assert_eq!(report["packet_error"]["general_status"], 0x08);
        assert_eq!(report["forward_close"]["outcome"], "confirmed");
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode class3-routed-packet-unsupported"]
    fn explore_retains_the_class3_route_on_a_packet_rejection() {
        let route = "1/2/2/192.0.2.100/1/0";
        let (mut device, ctx, size) = explore_connected_packet("127.0.0.1", Some(route), 504, None);
        let labels = draw(&mut device, &ctx, size);
        assert!(
            labels
                .iter()
                .any(|(text, _)| text == &format!("Connection route · {route}"))
        );
        assert!(
            labels
                .iter()
                .any(|(text, _)| text.starts_with("Multiple Service Packet failed"))
        );
        assert!(
            labels
                .iter()
                .any(|(text, _)| text == "Forward_Close · confirmed")
        );
        let report = save_explore_report(&mut device, &ctx, size);
        assert_eq!(report["connection_route"], route);
        assert_eq!(report["results"], serde_json::json!([]));
        assert_eq!(report["packet_error"]["general_status"], 0x08);
        assert_eq!(report["forward_close"]["outcome"], "confirmed");
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode class3-large-packet"]
    fn explore_requests_and_reports_the_selected_large_class3_size() {
        let (mut device, ctx, size) = explore_connected_packet("127.0.0.1", None, 4002, None);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Class 3 request size",
            "Large Forward_Open · 4002 bytes requested",
            "Serial · Reply",
            "Forward_Close · confirmed",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        let report = save_explore_report(&mut device, &ctx, size);
        assert_eq!(report["class3_size"], 4002);
        assert_eq!(report["large_forward_open"], true);
        assert_eq!(report["forward_close"]["outcome"], "confirmed");
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode class3-routed-large-reply-packet"]
    fn explore_reports_directional_class3_sizes() {
        let route = "1/2/2/192.0.2.100/1/0";
        let (mut device, ctx, size) =
            explore_connected_packet("127.0.0.1", Some(route), 96, Some(800));
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Class 3 reply size",
            "Large Forward_Open · request 96 bytes · reply 800 bytes",
            "Forward_Close · confirmed",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        let report = save_explore_report(&mut device, &ctx, size);
        assert_eq!(report["class3_size"], 96);
        assert_eq!(report["class3_reply_size"], 800);
        assert_eq!(report["large_forward_open"], true);
        assert_eq!(report["forward_close"]["outcome"], "confirmed");
    }

    #[test]
    fn loading_a_saved_read_restores_its_reply_editor() {
        let ctx = egui::Context::default();
        let size = egui::vec2(1240.0, 860.0);
        let mut device = Device::new(1, None);
        device.tab = Tab::Explore;
        let saved = toml::from_str(
            r#"
name = "Test reply"
reply_bytes = 32
selection = { offset = 2, kind = "U16", big_endian = true, swap = "bytes_in_words" }
path = { class = 4, instance = 101, attribute = 3 }
"#,
        )
        .unwrap();
        device.preferences.cip_reads.push(saved);
        let labels = draw(&mut device, &ctx, size);
        assert!(!labels.iter().any(|(text, _)| text == "Byte offset"));

        click(&mut device, &ctx, size, "Saved reads");
        click(&mut device, &ctx, size, "Test reply");
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Byte offset",
            "U16",
            "Big endian",
            "Swap bytes within words",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        click(&mut device, &ctx, size, "Save / update read");
        assert_eq!(device.preferences.cip_reads[0].reply_bytes, Some(32));
        assert!(!device.explorer.busy() && device.connection.is_none());
    }

    #[test]
    fn persistent_actions_navigate_and_stop_capture_from_another_tab() {
        let ctx = egui::Context::default();
        let mut device = Device::new(1, None);
        let size = egui::vec2(900.0, 580.0);
        click(&mut device, &ctx, size, "Record CSV…");
        assert_eq!(device.tab, Tab::Logging);
        assert!(device.capture.is_none());
        click(&mut device, &ctx, size, "Profiles…");
        assert!(device.profile_dialog);
        assert!(
            draw(&mut device, &ctx, size)
                .iter()
                .any(|(text, _)| text == "Device profiles")
        );
        device.profile_dialog = false;

        let mut id = [0; 8];
        getrandom::fill(&mut id).unwrap();
        let directory =
            std::env::temp_dir().join(format!("eip-workspace-{:016x}", u64::from_le_bytes(id)));
        assert!(!directory.exists());
        device.preferences.directory = directory.display().to_string();
        device.start_capture();
        assert!(device.capturing);
        let sink = device.capture.as_ref().unwrap().sink.clone();
        sink.record(Instant::now(), 1, 1, 1, &[0; 4]);
        device.tab = Tab::Inputs;
        click(&mut device, &ctx, size, "Stop capture and flush");
        assert!(!device.capturing);
        assert_eq!(sink.written.load(Relaxed), 1);
        drop(sink);
        drop(device);
        for file in fs::read_dir(&directory).unwrap() {
            fs::remove_file(file.unwrap().path()).unwrap();
        }
        fs::remove_dir(directory).unwrap();
    }

    fn operator_owner_review_device() -> Device {
        let mut device = Device::new(1, None);
        device.toml_path = concat!(env!("CARGO_MANIFEST_DIR"), "/samples/operator-loopback.toml").into();
        device.load_profile();
        assert!(device.error.is_none(), "{:?}", device.error);
        let settings = &mut device.settings;
        settings.input_only = false;
        settings.output_instance = 100;
        settings.output_size = 2;
        settings.output_hex = "12 34".into();
        settings.input_run_idle = true;
        settings.output_run_idle = true;
        settings.config_size = 3;
        settings.config_hex = "AA BB CC".into();
        settings.input_rpi_us = 8_000;
        settings.output_rpi_us = 8_000;
        device
    }

    fn configure_operator_output_seed(device: &mut Device) {
        use assembly_scanner::operator::{CopyRange, OutputSeed, SettingsRead};

        let panel = device.preferences.operator.as_mut().unwrap();
        panel.settings_read = Some(SettingsRead {
            path: ReadPath {
                class: 4,
                instance: 101,
                attribute: Some(3),
            },
            reply_bytes: 3,
            fields: vec![],
        });
        panel.output_seed = Some(OutputSeed {
            copies: vec![CopyRange {
                input_offset: 1,
                output_offset: 0,
                bytes: 2,
            }],
            require_zero: vec![],
        });
    }

    #[test]
    fn operator_owner_action_requires_identity_and_a_fresh_output_seed() {
        let mut device = operator_owner_review_device();
        configure_operator_output_seed(&mut device);
        device.connect_dialog = true;
        let ctx = egui::Context::default();
        let size = egui::vec2(1100.0, 900.0);
        draw(&mut device, &ctx, size);
        let labels = draw(&mut device, &ctx, size);
        assert!(labels.iter().any(|(text, _)| text == "Connect as owner"));
        assert!(!labels.iter().any(|(text, _)| {
            text == "Ownership and these output/configuration writes are authorized"
        }));
        click(&mut device, &ctx, size, "Connect as owner");
        assert!(device.connection.is_none());

        device.verified_identity = Some(IdentityPin {
            key: (0, 12, 1),
            serial: 0x12345678,
        });
        let labels = draw(&mut device, &ctx, size);
        assert!(
            labels
                .iter()
                .any(|(text, _)| text == "Read and stage current settings")
        );
        click(&mut device, &ctx, size, "Connect as owner");
        assert!(device.connection.is_none());
        assert!(device.error.is_none());
        assert!(!device.writes_confirmed);
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode operator-seeded-owner on localhost"]
    fn operator_connect_as_owner_authorizes_the_reviewed_connection() {
        use assembly_scanner::operator::{Action, Command};

        let mut device = operator_owner_review_device();
        configure_operator_output_seed(&mut device);
        device.settings.config_size = 0;
        device.settings.config_hex.clear();
        device.preferences.operator.as_mut().unwrap().quick_connect = Some(IdentityPin {
            key: (0, 12, 1),
            serial: 0x12345678,
        });
        device.settings.output_hex = "00 34".into();
        let seed = device.preferences.operator.as_mut().unwrap().output_seed.as_mut().unwrap();
        seed.copies[0].input_offset = 2;
        seed.copies[0].output_offset = 1;
        seed.copies[0].bytes = 1;
        device.settings.output_fields.push(model::CaptureField {
            name: "command".into(),
            selection: toml::from_str("offset = 0\nkind = \"U8\"\nbig_endian = true").unwrap(),
        });
        device.preferences.operator.as_mut().unwrap().actions.push(Action {
            label: "Pulse command".into(),
            direct: true,
            command: Some(Command {
                output: "command".into(),
                value: "170".into(),
                idle: "0".into(),
                hold_ms: 80,
                require_stable: false,
            }),
            unavailable: None,
        });
        let ctx = egui::Context::default();
        let size = egui::vec2(1100.0, 900.0);
        assert_eq!(device.settings.output().unwrap(), [0x00, 0x34]);
        click(&mut device, &ctx, size, "Connect as owner");
        assert!(device.operator.connecting(), "{:?}", device.error);
        assert!(!device.connect_dialog);
        let deadline = Instant::now() + Duration::from_secs(6);
        while device.operator.reading() {
            assert!(Instant::now() < deadline, "The settings read did not finish");
            device.poll_operator(&[]);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(device.error.is_none(), "{:?}", device.error);
        assert_eq!(device.settings.output().unwrap(), [0x00, 0x2c]);
        assert!(device.connection.is_some());
        assert!(device.verified_identity.is_some());
        crate::gui::tests::poll_until(&mut device, |device| device.status.valid >= 8);
        assert_eq!(device.connection.as_ref().unwrap().output_bytes(), [0x00, 0x2c]);
        assert!(!device.writes_confirmed);

        click(&mut device, &ctx, size, "Pulse command");
        assert!(device.error.is_none(), "{:?}", device.error);
        assert_eq!(device.notice.as_deref(), Some("Sending Pulse command…"));
        let labels = draw(&mut device, &ctx, size);
        assert!(!labels.iter().any(|(text, _)| text == "Send reviewed change"));
        let deadline = Instant::now() + Duration::from_secs(6);
        while !device.notice.as_ref().is_some_and(|notice| notice.contains("returned to idle")) {
            assert!(Instant::now() < deadline, "The command pulse did not finish");
            device.poll_operator(&[]);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(device.connection.as_ref().unwrap().output_bytes(), [0x00, 0x2c]);
        device.disconnect();
        crate::gui::tests::poll_until(&mut device, |device| !device.link_busy());
        assert!(device.status.forward_close.as_ref().unwrap().is_confirmed());
    }

    #[test]
    #[ignore = "requires tools/loopback_adapter.py --mode operator-settings on localhost"]
    fn operator_one_click_rejects_an_unexpected_identity() {
        let mut device = operator_owner_review_device();
        configure_operator_output_seed(&mut device);
        device.settings.config_size = 0;
        device.settings.config_hex.clear();
        device.preferences.operator.as_mut().unwrap().quick_connect = Some(IdentityPin {
            key: (0, 12, 1),
            serial: 0x12345679,
        });
        click(&mut device, &egui::Context::default(), egui::vec2(1100.0, 900.0), "Connect as owner");
        assert!(device.operator.connecting(), "{:?}", device.error);
        let deadline = Instant::now() + Duration::from_secs(6);
        while device.operator.connecting() {
            assert!(Instant::now() < deadline, "Identity check did not finish");
            device.poll_operator(&[]);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(device.error.as_deref(), Some("Settings read found a different adapter"));
        assert!(device.connection.is_none());
        assert!(!device.writes_confirmed);
        assert_eq!(device.settings.output().unwrap(), [0x12, 0x34]);
    }

    #[test]
    fn owner_review_displays_write_effects_without_connecting() {
        let ctx = egui::Context::default();
        let mut device = Device::new(1, None);
        device.device = "192.0.2.10".into();
        device.local = "192.0.2.11".into();
        device.settings.input_only = false;
        device.settings.output_size = 12;
        device.settings.output_min_size = Some(2);
        device.settings.output_hex = "11 22".into();
        device.settings.config_size = 3;
        device.settings.config_hex = "AA BB CC".into();
        device.settings.output_run_idle = true;
        device.connect_dialog = true;
        let size = egui::vec2(900.0, 580.0);
        draw(&mut device, &ctx, size);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Review connection",
            "Staged outputs · 11 22",
            "Variable O->T · 2–12 payload bytes",
            "Initial output length · 2 bytes",
            "Configuration bytes · AA BB CC",
            "Connecting requests output ownership and sends the staged output bytes.",
            "Connecting applies the staged configuration bytes.",
            "The scanner will assert Run in the O->T header.",
            "Ownership and these output/configuration writes are authorized",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        assert!(!device.bench_confirmed && !device.writes_confirmed);
        assert!(device.connection.is_none() && device.capture.is_none());
    }

    #[test]
    fn adding_eds_outputs_preserves_staged_bytes_and_pending_values() {
        let source = include_str!("../../samples/loopback.eds")
            .replace(
                "[Assembly]",
                concat!(
                    "Param2 = 0,,,0,0xC3,2,\"Command value\";\n",
                    "Param3 = 0,,,0,0xC6,1,\"Mode\";\n",
                    "Param4 = 0,,,0,0xC1,,\"Enable\";\n",
                    "[Assembly]"
                ),
            )
            .replace(
                "[Connection Manager]",
                "Assem102 = \"Outputs\", \"\", ,0x0001,,,8,Param3,3,,1,Param4,4,,,Param2;\n[Connection Manager]",
            )
            .replace("0x02010002", "0x04010002")
            .replace("0x22440305", "0x22440405")
            .replace("Param1,0,,", "Param1,,Assem102,")
            .replace("2C FE", "2C 66");
        let mut device = Device::new(1, None);
        device.profiles = eds::parse(&source).unwrap();
        device.select_profile(Some(0));
        device.settings.output_hex = "11 22 33 44".into();
        device.settings.config_hex = "AA BB".into();
        let existing = CaptureField {
            name: "mode".into(),
            selection: Selection {
                kind: Kind::U8,
                ..Selection::default()
            },
        };
        device.settings.output_fields.push(existing.clone());
        device.output_entries.push("17".into());
        device.tab = Tab::Mappings;
        let ctx = egui::Context::default();
        let size = egui::vec2(1240.0, 860.0);

        device.settings.output_instance = 103;
        let labels = draw(&mut device, &ctx, size);
        assert!(
            !labels
                .iter()
                .any(|(text, _)| text == "EDS output mapping suggestions")
        );
        device.settings.output_instance = 102;
        click(&mut device, &ctx, size, "EDS output mapping suggestions");
        let labels = draw(&mut device, &ctx, size);
        assert!(
            labels
                .iter()
                .any(|(text, _)| text == "Enable · byte 1, bit 3 · Bool")
        );
        click(&mut device, &ctx, size, "Add to named outputs (2)");

        assert_eq!(device.settings.output_fields.len(), 3);
        assert_eq!(device.settings.output_fields[0], existing);
        assert_eq!(device.settings.output_fields[1].name, "Enable");
        assert_eq!(device.settings.output_fields[2].name, "Command_value");
        assert_eq!(device.output_entries, ["17"]);
        assert_eq!(device.settings.output_hex, "11 22 33 44");
        assert_eq!(device.settings.config_hex, "AA BB");
        assert!(!device.writes_confirmed && !device.bench_confirmed);
        assert!(device.connection.is_none());
        device.settings.stage_output(1, "true").unwrap();
        assert_eq!(device.settings.output().unwrap(), [0x11, 0x2a, 0x33, 0x44]);
        device.settings.stage_output(1, "false").unwrap();
        assert_eq!(device.settings.output().unwrap(), [0x11, 0x22, 0x33, 0x44]);
        device.settings.stage_output(2, "-300").unwrap();
        assert_eq!(device.settings.output().unwrap(), [0x11, 0x22, 0xd4, 0xfe]);
    }

    #[test]
    fn connection_review_shows_only_out_of_range_rpi_requests() {
        let ctx = egui::Context::default();
        let mut device = Device::new(1, None);
        let source = include_str!("../../samples/loopback.eds")
            .replace("1000,1000000,1000", "2000,1000000,2000");
        device.profiles = eds::parse(&source).unwrap();
        device.select_profile(Some(0));
        device.settings.input_rpi_us = 1_000;
        device.connect_dialog = true;
        let size = egui::vec2(1240.0, 860.0);
        draw(&mut device, &ctx, size);
        let labels = draw(&mut device, &ctx, size);
        assert!(labels.iter().any(|(text, _)| {
            text == "T->O input RPI · 1000 µs requested · EDS Param1 · 2000–1000000 µs · Requested interval below minimum"
        }));
        assert!(
            !labels
                .iter()
                .any(|(text, _)| text.starts_with("O->T output RPI"))
        );
        assert_eq!(device.settings.input_rpi_us, 1_000);
        assert!(device.connection.is_none());
    }

    #[test]
    fn review_shows_the_eds_identity_comparison() {
        let ctx = egui::Context::default();
        let mut device = Device::new(1, None);
        device.profiles = eds::parse(include_str!("../../samples/loopback.eds")).unwrap();
        device.select_profile(Some(0));
        device.connect_dialog = true;
        let identity = scanner::Identity {
            vendor: 0,
            device_type: 12,
            code: 7,
            major: 1,
            minor: 2,
            status: 0,
            serial: 1234,
            name: "Fixture".into(),
        };
        device.status.identity = Some(identity.clone());
        let size = egui::vec2(1240.0, 860.0);
        draw(&mut device, &ctx, size);
        let labels = draw(&mut device, &ctx, size);
        for expected in [
            "Adapter identity differs from the selected EDS.",
            "Product code · EDS 1 · adapter 7",
            "Minor revision · EDS 0 · adapter 2",
        ] {
            assert!(
                labels.iter().any(|(text, _)| text == expected),
                "{expected}"
            );
        }
        device.status.identity = Some(scanner::Identity {
            code: 1,
            minor: 0,
            ..identity
        });
        let labels = draw(&mut device, &ctx, size);
        assert!(
            labels
                .iter()
                .any(|(text, _)| text == "EDS identity matches on 5 declared fields.")
        );
        assert!(device.connection.is_none() && device.verified_identity.is_none());
    }

    #[test]
    fn configuration_editor_stages_eds_boolean_locally() {
        let source = include_str!("../../samples/loopback.eds")
            .replace(
                "[Assembly]",
                concat!(
                    "Param2 = 0,,,0x0010,0xC6,1,\"Reserved value\";\n",
                    "Param3 = 0,,,0,0xC1,,\"Enable flag\";\n",
                    "[Assembly]"
                ),
            )
            .replace(
                "[Connection Manager]",
                "Assem201 = \"Configuration\", \"\", 2,0,,,8,Param2,1,Param3,7,;\n[Connection Manager]",
            )
            .replace("    0,,", "    ,Assem201,");
        let mut device = Device::new(1, None);
        device.profiles = eds::parse(&source).unwrap();
        device.select_profile(Some(0));
        let layout = device.profiles[0].configuration_layout.as_ref().unwrap();
        assert_eq!(layout.fields.len(), 1);
        assert_eq!(layout.skipped_members, 1);
        assert!(device.settings.config_hex.is_empty());
        let ctx = egui::Context::default();
        let size = egui::vec2(1240.0, 1200.0);
        click(&mut device, &ctx, size, "Configuration and advanced timing");
        device.settings.config_instance = Some(2);
        let labels = draw(&mut device, &ctx, size);
        assert!(
            !labels
                .iter()
                .any(|(text, _)| text == "Stage typed configuration values")
        );
        device.settings.config_instance = Some(1);
        click(&mut device, &ctx, size, "Stage typed configuration values");
        draw(&mut device, &ctx, size);
        device.configuration_entries[0] = "true".into();
        click(&mut device, &ctx, size, "Stage");
        assert!(device.settings.config_hex.is_empty());
        device.settings.config_hex = "A5 A0".into();
        device.writes_confirmed = true;
        click(&mut device, &ctx, size, "Stage");
        assert_eq!(device.settings.config_hex, "A5 A1");
        assert!(!device.writes_confirmed);
        assert!(device.settings.output_hex.is_empty());
        assert!(device.connection.is_none());
    }
}

impl Tab {
    const ALL: [Self; 8] = [
        Self::Device,
        Self::Explore,
        Self::Inputs,
        Self::Outputs,
        Self::Logging,
        Self::Mappings,
        Self::Integration,
        Self::Diagnostics,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Operator => "Operator",
            Self::Device => "Device",
            Self::Explore => "Explore",
            Self::Inputs => "Inputs",
            Self::Outputs => "Outputs",
            Self::Logging => "Logging",
            Self::Mappings => "Mappings",
            Self::Integration => "Integration",
            Self::Diagnostics => "Diagnostics",
        }
    }
}

impl Device {
    pub(super) fn show(&mut self, ctx: &egui::Context, reserved_ports: &[(Ipv4Addr, u16)]) {
        egui::TopBottomPanel::top("connection").show(ctx, |ui| {
            ui.push_id(self.id, |ui| {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.heading(&self.name);
                    ui.label(&self.device);
                    ui.colored_label(
                        if self.link_busy() { CYAN } else { AMBER },
                        self.state_label(),
                    );
                    if self.connection.is_some() {
                        if ui.button("Disconnect").clicked() {
                            self.disconnect();
                        }
                    } else if self.reconnect_pending().is_some() {
                        if ui.button("Cancel reconnect").clicked() {
                            self.disconnect();
                        }
                    } else if self.operator.connecting() {
                        ui.spinner();
                        ui.label("Verifying adapter and staging outputs…");
                    } else if self.preferences.operator.as_ref()
                        .is_some_and(|panel| panel.quick_connect.is_some())
                    {
                        if ui.add_enabled(
                            self.identity_task.is_none() && !self.operator.reading(),
                            egui::Button::new("Connect as owner"),
                        ).clicked()
                            && let Err(error) = self.begin_operator_connect()
                        {
                            self.error = Some(error);
                        }
                    } else if ui
                        .add_enabled(self.identity_task.is_none(), egui::Button::new("Connect…"))
                        .clicked()
                    {
                        self.connect_dialog = true;
                    }
                    if self.capturing {
                        if ui.button("Stop capture and flush").clicked() {
                            self.stop_capture();
                        }
                    } else if ui.button("Record CSV…").clicked() {
                        self.tab = Tab::Logging;
                    }
                    if ui.button("Profiles…").clicked() {
                        self.profile_dialog = true;
                    }
                });
                self.alerts(ui);
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if self.preferences.operator.is_some() {
                        ui.selectable_value(&mut self.tab, Tab::Operator, Tab::Operator.label());
                        let expanded = self.tab != Tab::Operator;
                        if ui.selectable_label(expanded, "Workbench tools").clicked() {
                            self.tab = if expanded { Tab::Operator } else { Tab::Device };
                        }
                    }
                    if self.tab != Tab::Operator {
                        for tab in Tab::ALL {
                            ui.selectable_value(&mut self.tab, tab, tab.label());
                        }
                    }
                });
            });
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.push_id(self.id, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(self.tab)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_max_width(1000.0);
                        if matches!(self.tab, Tab::Device | Tab::Mappings | Tab::Integration)
                            && (self.link_busy() || self.capturing)
                        {
                            ui.colored_label(
                                AMBER,
                                "Disconnect and stop capture to edit this setup.",
                            );
                        }
                        match self.tab {
                            Tab::Operator => self.show_operator(ui),
                            Tab::Device => self.setup(ui),
                            Tab::Explore => self.explore(ui),
                            Tab::Inputs => {
                                self.input_health(ui);
                                self.inputs(ui);
                            }
                            Tab::Outputs => self.outputs(ui),
                            Tab::Logging => self.logging(ui),
                            Tab::Mappings => self.mappings(ui),
                            Tab::Integration => {
                                title(ui, "Software integration");
                                ui.label("Share input data with local programs or a broker.");
                                ui.add_enabled_ui(!self.link_busy() && !self.capturing, |ui| {
                                    self.edit_integration(ui)
                                });
                            }
                            Tab::Diagnostics => self.diagnostics(ui),
                        }
                    });
            });
        });
        self.dialogs(ctx, reserved_ports);
    }

    fn alerts(&mut self, ui: &mut Ui) {
        if let Some(error) = self
            .error
            .as_ref()
            .or(self.status.network_error.as_ref())
            .or(self.status.cip_error.as_ref())
            .or(self.status.identity_error.as_ref())
        {
            ui.colored_label(RED, error);
        } else if let Some(notice) = &self.notice {
            ui.colored_label(CYAN, notice);
        }
        let disk_error = self
            .capture
            .as_ref()
            .and_then(|capture| capture.sink.error.lock().unwrap().clone());
        if let Some(error) = disk_error {
            ui.colored_label(RED, format!("CSV writer error · {error}"));
        }
        let overruns = self
            .capture
            .as_ref()
            .map_or(0, |capture| capture.sink.overrun.load(Relaxed));
        if self.status.timeouts != 0 || self.status.gaps != 0 || overruns != 0 {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    AMBER,
                    format!(
                        "Timeouts {} · Packet gaps {} · CSV overruns {overruns}",
                        self.status.timeouts, self.status.gaps
                    ),
                );
                if ui.small_button("Review diagnostics").clicked() {
                    self.tab = Tab::Diagnostics;
                }
            });
        }
    }

    fn input_health(&self, ui: &mut Ui) {
        let age = self.connection.as_ref().map_or_else(
            || self.status.last_input.map(|stamp| stamp.elapsed()),
            Connection::input_age,
        );
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("Accepted input packets {}", self.status.valid));
            if self.status.valid != 0
                && self
                    .active
                    .as_ref()
                    .is_some_and(|settings| settings.input_min_size.is_some())
            {
                ui.label(format!("Last input · {} bytes", self.status.input.len()));
            }
            ui.label(age.map_or_else(
                || "No input received".into(),
                |age| format!("Last input {:.2} ms ago", age.as_secs_f64() * 1000.0),
            ));
            if let Some((ot, input)) = self.status.actual {
                ui.label(format!(
                    "Actual intervals · Input {input} µs · Output {ot} µs"
                ));
            }
        });
    }

    fn dialogs(&mut self, ctx: &egui::Context, reserved_ports: &[(Ipv4Addr, u16)]) {
        if self.profile_dialog {
            let mut open = true;
            egui::Window::new("Device profiles")
                .id(egui::Id::new(("profiles-dialog", self.id)))
                .open(&mut open)
                .default_width(620.0)
                .show(ctx, |ui| self.profile_controls(ui));
            self.profile_dialog = open;
        }
        if self.connect_dialog && !self.link_busy() {
            let mut open = true;
            egui::Window::new("Review connection")
                .id(egui::Id::new(("connect-dialog", self.id)))
                .open(&mut open)
                .default_width(620.0)
                .vscroll(true)
                .show(ctx, |ui| {
                    self.identity_view(ui);
                    ui.separator();
                    self.connection_review(ui, reserved_ports);
                    if let Some(error) = &self.error {
                        ui.colored_label(RED, error);
                    }
                });
            self.connect_dialog = open && !self.link_busy();
        } else {
            self.connect_dialog = false;
        }
    }
}
