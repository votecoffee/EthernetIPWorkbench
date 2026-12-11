use super::*;
use assembly_scanner::explicit::{
    Class3ConnectionSizes, ReadPacketExchange, SavedReadOutcome, SavedReadPacketPlan,
    SavedReadResult, UnconnectedPacketLimit, plan_saved_read_packets_with_reply_size,
};
use assembly_scanner::settings_file::Preferences;

fn mode_label(mode: SavedReadMode) -> &'static str {
    match mode {
        SavedReadMode::Sequential => "Unconnected sequential",
        SavedReadMode::Packet => "Unconnected Multiple Service Packet",
        SavedReadMode::Connected => "Class 3 sequential",
        SavedReadMode::ConnectedPacket => "Class 3 Multiple Service Packet",
    }
}

pub(super) fn controls(
    ui: &mut Ui,
    mode: &mut SavedReadMode,
    preferences: &mut Preferences,
    ready: bool,
) -> bool {
    ui.horizontal_wrapped(|ui| {
        ui.label("Read mode");
        ui.add_enabled_ui(ready, |ui| {
            egui::ComboBox::from_id_salt("saved-read-mode")
                .selected_text(mode_label(*mode))
                .show_ui(ui, |ui| {
                    for choice in [
                        SavedReadMode::Sequential,
                        SavedReadMode::Packet,
                        SavedReadMode::Connected,
                        SavedReadMode::ConnectedPacket,
                    ] {
                        ui.selectable_value(mode, choice, mode_label(choice));
                    }
                });
        });
    });
    if matches!(
        mode,
        SavedReadMode::Connected | SavedReadMode::ConnectedPacket
    ) {
        ui.add_enabled_ui(ready, |ui| {
            ui.horizontal_wrapped(|ui| {
                edit_class3_size(ui, "Class 3 request size", &mut preferences.cip_class3_size);
                let request = preferences.cip_class3_size;
                let reply = preferences.class3_reply_size_for_reads();
                ui.small(class3_open_name(request, reply));
            });
            let mut separate_reply = preferences.cip_class3_reply_size.is_some();
            if ui
                .checkbox(&mut separate_reply, "Use separate Class 3 reply size")
                .changed()
            {
                preferences.cip_class3_reply_size =
                    separate_reply.then_some(preferences.cip_class3_size);
            }
            if let Some(reply_size) = &mut preferences.cip_class3_reply_size {
                ui.horizontal_wrapped(|ui| edit_class3_size(ui, "Class 3 reply size", reply_size));
            }
        });
    }
    if *mode == SavedReadMode::Packet {
        ui.add_enabled_ui(ready, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Unconnected CIP packet limit");
                let mut bytes = preferences.cip_unconnected_packet_limit.bytes();
                if ui
                    .add(egui::DragValue::new(&mut bytes).range(UnconnectedPacketLimit::RANGE).suffix(" bytes"))
                    .on_hover_text("Planning limit in both directions. A routed request includes its Unconnected Send wrapper.")
                    .changed()
                    && let Ok(limit) = UnconnectedPacketLimit::try_from(bytes)
                {
                    preferences.cip_unconnected_packet_limit = limit;
                }
            });
        });
    }
    if matches!(mode, SavedReadMode::Packet | SavedReadMode::ConnectedPacket) {
        ui.add_enabled_ui(ready, |ui| {
            ui.checkbox(&mut preferences.cip_split_on_size_rejection, "Split on CIP packet size rejection")
                .on_hover_text("Retry a rejected group of saved reads in smaller packets on the same session when CIP returns 0x1A or 0x1B.");
        });
    }
    let reads = &preferences.cip_reads;
    let route_error = mode.validate_routes(reads).err();
    let preview = (!reads.is_empty()
        && route_error.is_none()
        && matches!(mode, SavedReadMode::Packet | SavedReadMode::ConnectedPacket))
    .then(|| {
        plan_saved_read_packets_with_reply_size(
            reads,
            *mode,
            preferences.saved_read_sizes(),
            preferences.class3_reply_size_for_reads(),
        )
    });
    let run = ui
        .add_enabled(
            ready
                && !reads.is_empty()
                && route_error.is_none()
                && preview.as_ref().is_none_or(|plan| plan.is_ok()),
            egui::Button::new("Read all saved"),
        )
        .clicked();
    if let Some(error) = route_error {
        ui.colored_label(
            AMBER,
            format!("{error}. Choose Unconnected sequential to run this list."),
        );
    }
    match preview {
        Some(Ok(plan)) => show_packet_plan(ui, &plan),
        Some(Err(error)) => {
            ui.colored_label(AMBER, error);
        }
        None => {}
    }
    run
}

fn show_packet_plan(ui: &mut Ui, plan: &SavedReadPacketPlan) {
    ui.collapsing(format!("Packet plan ({})", plan.packets.len()), |ui| {
        ui.small(format!(
            "CIP limits · request {} bytes · reply {} bytes",
            plan.request_limit_bytes, plan.reply_limit_bytes
        ));
        if plan.route_request_overhead_bytes != 0 {
            ui.small(format!(
                "Unconnected Send route and wrapper · {} bytes per request",
                plan.route_request_overhead_bytes
            ));
        }
        egui::Grid::new("saved-read-packet-plan")
            .striped(true)
            .show(ui, |ui| {
                for label in [
                    "Saved reads",
                    "Request bytes",
                    "Estimated reply bytes",
                    "Unknown reply sizes",
                ] {
                    ui.strong(label);
                }
                ui.end_row();
                for packet in &plan.packets {
                    ui.label(format!(
                        "{}–{}",
                        packet.first_read,
                        packet.first_read + packet.read_count - 1
                    ));
                    ui.label(packet.request_bytes.to_string());
                    ui.label(packet.estimated_reply_bytes.to_string());
                    ui.label(packet.replies_without_size.to_string());
                    ui.end_row();
                }
            });
        if plan
            .packets
            .iter()
            .any(|packet| packet.replies_without_size != 0)
        {
            ui.small("For reads without a size hint, the estimate includes reply framing only.");
        }
    });
}

fn edit_class3_size(ui: &mut Ui, label: &str, size: &mut Class3Size) {
    ui.label(label);
    let mut bytes = size.bytes();
    if ui
        .add(
            egui::DragValue::new(&mut bytes)
                .range(Class3Size::RANGE)
                .suffix(" bytes"),
        )
        .on_hover_text("Includes the two-byte Class 3 sequence.")
        .changed()
        && let Ok(updated) = Class3Size::try_from(bytes)
    {
        *size = updated;
    }
}

fn class3_open_name(request: Class3Size, reply: Class3Size) -> &'static str {
    if (Class3ConnectionSizes { request, reply }).uses_large_forward_open() {
        "Large Forward_Open"
    } else {
        "Forward_Open"
    }
}

pub(super) fn show(
    ui: &mut Ui,
    report: &SavedReadReport,
    saved_report: Option<&Path>,
    can_save: bool,
) -> bool {
    ui.collapsing("Saved read results", |ui| {
        let batch = &report.batch;
        ui.small(format!(
            "{} · {} · Local NIC {}",
            mode_label(report.mode),
            batch.adapter_or_bridge,
            batch.local_ip
        ));
        if let Some(route) = &report.connection_route {
            ui.small(format!("Connection route · {route}"));
        }
        if let Some(request) = report.class3_size {
            let reply = report.class3_reply_size.unwrap_or(request);
            let service = class3_open_name(request, reply);
            if request == reply {
                ui.small(format!("{service} · {} bytes requested", request.bytes()));
            } else {
                ui.small(format!(
                    "{service} · request {} bytes · reply {} bytes",
                    request.bytes(),
                    reply.bytes()
                ));
            }
        }
        if let Some(limit) = report.unconnected_packet_limit {
            ui.small(format!(
                "Unconnected CIP packet limit · {} bytes",
                limit.bytes()
            ));
        }
        if let Some(error) = &report.packet_error {
            let range = report
                .failed_packet
                .as_ref()
                .map_or_else(String::new, |packet| {
                    format!(
                        " · saved reads {}–{}",
                        packet.first_read,
                        packet.first_read + packet.read_count - 1
                    )
                });
            ui.colored_label(
                AMBER,
                format!("Multiple Service Packet failed{range} · {error}"),
            );
        }
        if let Some(close) = &report.forward_close {
            let message = format!("Forward_Close · {close}");
            if close.is_confirmed() {
                ui.small(message);
            } else {
                ui.colored_label(AMBER, message);
            }
        }
        show_packet_exchanges(ui, &report.packet_exchanges);
        let save = ui
            .add_enabled(can_save, egui::Button::new("Save JSON"))
            .on_hover_text("Save the batch to the output directory in Logging.")
            .clicked();
        if let Some(path) = saved_report {
            ui.small(format!("Saved {}", path.display()));
        }
        egui::ScrollArea::vertical()
            .id_salt("batch-replies")
            .max_height(260.0)
            .show(ui, |ui| {
                for (index, result) in batch.results.iter().enumerate() {
                    ui.push_id(index, |ui| show_result(ui, result));
                }
            });
        save
    })
    .body_returned
    .unwrap_or(false)
}

fn show_packet_exchanges(ui: &mut Ui, exchanges: &[ReadPacketExchange]) {
    if exchanges.is_empty() {
        return;
    }
    ui.collapsing("Packet sizes", |ui| {
        egui::Grid::new("saved-read-packet-exchanges")
            .striped(true)
            .show(ui, |ui| {
                for label in [
                    "Saved reads",
                    "Request bytes",
                    "Estimated reply bytes",
                    "Observed reply bytes",
                    "Outcome",
                ] {
                    ui.strong(label);
                }
                ui.end_row();
                for exchange in exchanges {
                    let plan = &exchange.estimate;
                    ui.label(format!(
                        "{}–{}",
                        plan.first_read,
                        plan.first_read + plan.read_count - 1
                    ));
                    ui.label(plan.request_bytes.to_string());
                    ui.label(plan.estimated_reply_bytes.to_string());
                    ui.label(
                        exchange
                            .reply_bytes
                            .map_or_else(|| "Unavailable".into(), |bytes| bytes.to_string()),
                    );
                    if let Some(rejection) = &exchange.split_rejection {
                        ui.colored_label(
                            AMBER,
                            format!(
                                "Split · CIP 0x{:02X} · {}",
                                rejection.general_status, rejection.reply_from
                            ),
                        );
                    } else if exchange.decoded {
                        ui.label("Decoded");
                    } else {
                        ui.colored_label(AMBER, "Failed");
                    }
                    ui.end_row();
                }
            });
        if exchanges
            .iter()
            .any(|exchange| exchange.estimate.replies_without_size != 0)
        {
            ui.small("For reads without a size hint, the estimate includes reply framing only.");
        }
    });
}

pub(super) fn show_result(ui: &mut Ui, result: &SavedReadResult) {
    let status = match &result.outcome {
        SavedReadOutcome::Reply(_) => "Reply",
        SavedReadOutcome::Rejected(_) => "CIP rejection",
        SavedReadOutcome::ExchangeFailed(_) => "Exchange failed",
        SavedReadOutcome::NotAttempted => "Not attempted",
    };
    let request = &result.request;
    ui.collapsing(format!("{} · {status}", request.name), |ui| {
        let path = request.path;
        let attribute = path
            .attribute
            .map_or_else(|| "all".into(), |id| format!("0x{id:X}"));
        ui.small(format!(
            "Class 0x{:X} · Instance 0x{:X} · Attribute {attribute}",
            path.class, path.instance,
        ));
        if let Some(route) = &request.route {
            ui.small(format!("Route {route}"));
        }
        match &result.outcome {
            SavedReadOutcome::Reply(bytes) => {
                ui.small(format!("{} bytes", bytes.len()));
                show_reply_payload(ui, bytes, &path.decode_reply(bytes, request.selection));
            }
            SavedReadOutcome::Rejected(error) | SavedReadOutcome::ExchangeFailed(error) => {
                ui.colored_label(AMBER, error.to_string());
            }
            SavedReadOutcome::NotAttempted => {
                ui.small("The explicit session ended before this request.");
            }
        }
    });
}
