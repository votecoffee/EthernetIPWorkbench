use super::*;
use assembly_scanner::operator::{self, Command, Editor, Panel};

struct SettingsReadTask {
    result: mpsc::Receiver<Result<Snapshot, String>>,
    purpose: SettingsReadPurpose,
}

enum SettingsReadPurpose {
    Inspect,
    StageReview,
    Connect(Box<Settings>),
}

#[derive(Default)]
pub(super) struct Runtime {
    drafts: Vec<String>,
    snapshot: Option<Snapshot>,
    reading: Option<SettingsReadTask>,
    review: Option<Review>,
    sending: Option<(String, mpsc::Receiver<()>)>,
}

impl Runtime {
    pub(super) fn reading(&self) -> bool {
        self.reading.is_some()
    }

    pub(super) fn connecting(&self) -> bool {
        self.reading
            .as_ref()
            .is_some_and(|task| matches!(task.purpose, SettingsReadPurpose::Connect(_)))
    }
}

struct Snapshot {
    bytes: Vec<u8>,
    received: Instant,
    device: Ipv4Addr,
    local: Ipv4Addr,
    route: String,
    identity: IdentityPin,
}

impl Snapshot {
    fn matches(&self, settings: &Settings, identity: IdentityPin) -> bool {
        self.received.elapsed() < Duration::from_secs(60)
            && self.device == settings.device_ip
            && self.local == settings.local_ip
            && self.route == settings.io_route
            && self.identity == identity
    }
}

struct Review {
    label: String,
    generation: u64,
    identity: IdentityPin,
    prior: Vec<u8>,
    bytes: Vec<u8>,
    idle: Option<Vec<u8>>,
    command: Option<Command>,
}

impl Device {
    pub(super) fn poll_operator(&mut self, reserved_ports: &[(Ipv4Addr, u16)]) {
        if let Some(task) = &self.operator.reading {
            let result = match task.result.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("Settings reader stopped".into()))
                }
                Err(mpsc::TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                let task = self.operator.reading.take().unwrap();
                match result {
                    Ok(snapshot) => {
                        self.notice = Some("Read device settings".into());
                        self.error = None;
                        let pin = snapshot.identity;
                        self.operator.snapshot = Some(snapshot);
                        if let Err(error) = self.finish_operator_read(task.purpose, pin, reserved_ports) {
                            self.error = Some(error);
                        }
                    }
                    Err(error) => self.error = Some(error),
                }
            }
        }
        if let Some((label, sent)) = &self.operator.sending {
            match sent.try_recv() {
                Ok(()) => {
                    self.notice = Some(format!(
                        "{label} sent and returned to idle. Check the device readback."
                    ));
                    self.operator.sending = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.error = Some(format!(
                        "{label} transmission unconfirmed. Check the device before repeating."
                    ));
                    self.operator.sending = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
    }

    fn finish_operator_read(
        &mut self,
        purpose: SettingsReadPurpose,
        pin: IdentityPin,
        reserved_ports: &[(Ipv4Addr, u16)],
    ) -> Result<(), String> {
        let Some(panel) = self.preferences.operator.clone() else {
            return Ok(());
        };
        if self.link_busy() {
            return Ok(());
        }
        match purpose {
            SettingsReadPurpose::StageReview if self.connect_dialog => {
                self.stage_operator_seed(&panel)?;
            }
            SettingsReadPurpose::Connect(expected) => {
                let cfg = self.current()?;
                if cfg != *expected || panel.quick_connect != Some(pin) || self.identity_task.is_some() {
                    return Err("Connection settings changed. Click Connect as owner again.".into());
                }
                panel.validate(&cfg)?;
                self.verified_identity = Some(pin);
                self.stage_operator_seed(&panel)?;
                self.bench_confirmed = true;
                self.writes_confirmed = true;
                self.connect(reserved_ports);
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn clear_operator_readbacks(&mut self) {
        self.operator.snapshot = None;
        self.operator.reading = None;
        self.operator.review = None;
    }

    fn operator_input(&self) -> Option<&[u8]> {
        let age = self.connection.as_ref()?.input_age()?;
        let (_, actual) = self.status.actual?;
        let freshness =
            Duration::from_micros(u64::from(actual) * 3).max(Duration::from_millis(100));
        if self.status.state != "Receiving" || age >= freshness {
            return None;
        }
        Some(&self.status.input)
    }

    fn operator_stable(&self, panel: &Panel) -> Option<bool> {
        let cfg = self.active.as_ref()?;
        let field = operator::field(&cfg.capture_fields, panel.stability_field.as_ref()?).ok()?;
        match field.decode(self.operator_input()?)? {
            model::Value::Bool(stable) => Some(stable),
            _ => None,
        }
    }

    fn operator_target(&self) -> Result<(&Settings, &Connection, IdentityPin), String> {
        let busy = self.operator.sending.is_some();
        if busy {
            return Err("A command is already in progress".into());
        }
        let connection = self
            .connection
            .as_ref()
            .ok_or("Connect to the adapter first")?;
        let settings = self.active.as_ref().ok_or("Connect to the adapter first")?;
        if settings.input_only {
            return Err("This connection uses an input-only heartbeat".into());
        }
        if self.operator_input().is_none() {
            return Err("Wait for fresh input before sending commands or settings".into());
        }
        let verified = self
            .verified_identity
            .ok_or("Read and verify the adapter identity before connecting")?;
        if self.status.identity.as_ref().map(Identity::pin) != Some(verified) {
            return Err("The active adapter does not match the verified identity".into());
        }
        Ok((settings, connection, verified))
    }

    fn review_operator_command(
        &mut self,
        panel: &Panel,
        label: &str,
        command: &Command,
    ) -> Result<(), String> {
        if command.require_stable && self.operator_stable(panel) != Some(true) {
            return Err("Wait for a stable reading".into());
        }
        let (cfg, connection, identity) = self.operator_target()?;
        let prior = connection.output_bytes();
        let bytes = command.encode(cfg, &prior)?;
        self.operator.review = Some(Review {
            label: label.into(),
            generation: self.generation,
            identity,
            prior,
            bytes,
            idle: None,
            command: Some(command.clone()),
        });
        Ok(())
    }

    fn review_operator_editor(
        &mut self,
        panel: &Panel,
        index: usize,
        edit: &Editor,
    ) -> Result<(), String> {
        if edit
            .apply_command
            .as_ref()
            .is_some_and(|cmd| cmd.require_stable)
            && self.operator_stable(panel) != Some(true)
        {
            return Err("Wait for a stable reading".into());
        }
        let (cfg, connection, identity) = self.operator_target()?;
        let prior = connection.output_bytes();
        self.check_operator_seed(panel, cfg, identity, &prior)?;
        if let Some(condition) = &edit.requires {
            let snapshot = self
                .operator
                .snapshot
                .as_ref()
                .filter(|snapshot| snapshot.matches(cfg, identity))
                .ok_or("Read settings before editing this field")?;
            let read = panel
                .settings_read
                .as_ref()
                .ok_or("No settings read defined")?;
            let seen = operator::field(&read.fields, &condition.readback)?.decode(&snapshot.bytes);
            let matches = match seen {
                Some(model::Value::Signed(n)) => n == condition.equals,
                Some(model::Value::Unsigned(n)) => i64::try_from(n) == Ok(condition.equals),
                _ => false,
            };
            if !matches {
                return Err(condition.message.clone());
            }
        }
        let updated = edit.encode(cfg, &prior, &self.operator.drafts[index])?;
        if updated == prior {
            return Err("The requested setting already matches the active output buffer".into());
        }
        let (bytes, idle) = match &edit.apply_command {
            Some(command) => (command.encode(cfg, &updated)?, Some(updated)),
            None => (updated, None),
        };
        self.operator.review = Some(Review {
            label: format!("Apply {}", edit.label),
            generation: self.generation,
            identity,
            prior,
            bytes,
            idle,
            command: edit.apply_command.clone(),
        });
        Ok(())
    }

    fn apply_operator_review(&mut self, panel: &Panel) -> Result<(), String> {
        let Some(review) = self.operator.review.take() else {
            return Ok(());
        };
        let (cfg, connection, identity) = self.operator_target()?;
        if review.idle.is_some() || review.command.is_none() {
            self.check_operator_seed(panel, cfg, identity, &review.prior)?;
        }
        if self.generation != review.generation || identity != review.identity {
            return Err("The connection changed. Review the operation again.".into());
        }
        if let Some(command) = review.command {
            if command.require_stable && self.operator_stable(panel) != Some(true) {
                return Err(
                    "Reading became unstable. Review the operation again when it is stable.".into(),
                );
            }
            let hold = Duration::from_millis(command.hold_ms);
            let result = match review.idle {
                Some(idle) => {
                    connection.pulse_output_then(&review.prior, review.bytes, idle, hold)?
                }
                None => connection.pulse_reviewed_output(&review.prior, review.bytes, hold)?,
            };
            self.operator.snapshot = None;
            self.notice = Some(format!("Sending {}…", review.label));
            self.operator.sending = Some((review.label, result));
        } else {
            connection.apply_reviewed_output(&review.prior, review.bytes)?;
            self.operator.snapshot = None;
            self.notice = Some(format!(
                "{} queued for cyclic transmission. Read settings to verify.",
                review.label
            ));
        }
        self.error = None;
        Ok(())
    }

    pub(super) fn begin_operator_connect(&mut self) -> Result<(), String> {
        let cfg = self.current()?;
        cfg.validate()?;
        let panel = self.preferences.operator.as_ref().ok_or("No operator profile")?;
        panel.validate(&cfg)?;
        let read = panel.settings_read.clone().ok_or("No settings read defined")?;
        self.connect_dialog = false;
        self.begin_operator_read(&read, SettingsReadPurpose::Connect(Box::new(cfg)))
    }

    fn begin_operator_read(
        &mut self,
        read: &operator::SettingsRead,
        purpose: SettingsReadPurpose,
    ) -> Result<(), String> {
        if self.operator.reading() {
            return Err("Wait for the settings read to finish".into());
        }
        let cfg = match &self.active {
            Some(cfg) => cfg.clone(),
            None => self.current()?,
        };
        let pin = match &purpose {
            SettingsReadPurpose::Connect(_) => {
                self.preferences.operator.as_ref().and_then(|panel| panel.quick_connect)
            }
            _ if self.connection.is_some() => self.status.identity.as_ref().map(Identity::pin),
            _ => self.verified_identity,
        }
        .ok_or("Read and verify the adapter identity first")?;
        let read = read.clone();
        let (send, receive) = mpsc::channel();
        std::thread::Builder::new()
            .name("operator-settings".into())
            .spawn(move || {
                let result = read.read(&cfg, pin).map(|bytes| Snapshot {
                    bytes,
                    received: Instant::now(),
                    device: cfg.device_ip,
                    local: cfg.local_ip,
                    route: cfg.io_route,
                    identity: pin,
                });
                let _ = send.send(result);
            })
            .map_err(|error| error.to_string())?;
        self.operator.snapshot = None;
        self.operator.reading = Some(SettingsReadTask {
            result: receive,
            purpose,
        });
        self.notice = None;
        self.error = None;
        Ok(())
    }

    pub(super) fn check_operator_connect(
        &self,
        cfg: &Settings,
        pin: Option<IdentityPin>,
    ) -> Result<(), String> {
        if let Some(panel) = &self.preferences.operator {
            panel.validate(cfg)?;
            if !cfg.input_only {
                let pin = pin.ok_or(
                    "Verify the adapter identity before connecting with operator controls",
                )?;
                self.check_operator_seed(panel, cfg, pin, &cfg.output()?)?;
            }
        }
        Ok(())
    }

    fn check_operator_seed(
        &self,
        panel: &Panel,
        cfg: &Settings,
        pin: IdentityPin,
        bytes: &[u8],
    ) -> Result<(), String> {
        if let Some(seed) = &panel.output_seed {
            let snapshot = self
                .operator
                .snapshot
                .as_ref()
                .filter(|snapshot| snapshot.matches(cfg, pin))
                .ok_or(
                    "Read current settings from this adapter before applying its output payload",
                )?;
            if seed.build(&snapshot.bytes, usize::from(cfg.output_size))? != bytes {
                return Err("Staged outputs differ from the current device settings.".into());
            }
        }
        Ok(())
    }

    fn stage_operator_seed(&mut self, panel: &Panel) -> Result<(), String> {
        let cfg = self.current()?;
        let pin = self
            .verified_identity
            .ok_or("Read adapter identity first")?;
        let fresh = self
            .operator
            .snapshot
            .as_ref()
            .filter(|snapshot| snapshot.matches(&cfg, pin))
            .ok_or("Refresh this adapter's settings before staging the initial output")?;
        let seed = panel
            .output_seed
            .as_ref()
            .ok_or("No output seed in this profile")?;
        self.settings.output_hex =
            model::hex(&seed.build(&fresh.bytes, usize::from(cfg.output_size))?);
        self.writes_confirmed = false;
        self.notice = Some(
            "Staged the current settings as initial outputs. Review the owner connection.".into(),
        );
        self.error = None;
        Ok(())
    }

    pub(super) fn operator_output_seed_ready(&mut self, ui: &mut Ui) -> bool {
        let Some(panel) = self.preferences.operator.as_ref() else {
            return true;
        };
        if panel.output_seed.is_none() {
            return true;
        }
        let (Some(read), Some(pin)) = (&panel.settings_read, self.verified_identity) else {
            return false;
        };
        if self.operator.reading() {
            ui.spinner();
            ui.label("Reading device settings…");
            return false;
        }
        let status = self
            .current()
            .and_then(|cfg| self.check_operator_seed(panel, &cfg, pin, &cfg.output()?));
        match status {
            Ok(()) => {
                ui.small("Current device settings are staged.");
                true
            }
            Err(message) => {
                ui.colored_label(AMBER, message);
                let read = read.clone();
                if ui.button("Read and stage current settings").clicked()
                    && let Err(error) = self.begin_operator_read(&read, SettingsReadPurpose::StageReview)
                {
                    self.error = Some(error);
                }
                false
            }
        }
    }

    pub(super) fn show_operator(&mut self, ui: &mut Ui) {
        let Some(panel) = self.preferences.operator.clone() else {
            return;
        };
        title(ui, &panel.title);
        if panel.stability_field.is_some() {
            match self.operator_stable(&panel) {
                Some(true) => ui.colored_label(CYAN, "Stable"),
                Some(false) => ui.colored_label(AMBER, "Unstable"),
                None => ui.label("Stability unavailable"),
            };
        }
        ui.horizontal_wrapped(|ui| {
            let bytes = self.operator_input();
            for readback in &panel.readbacks {
                let value = self
                    .active
                    .as_ref()
                    .and_then(|cfg| operator::field(&cfg.capture_fields, &readback.field).ok())
                    .zip(bytes)
                    .and_then(|(selection, bytes)| selection.decode(bytes));
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_min_width(145.0);
                    ui.strong(&readback.label);
                    ui.label(
                        RichText::new(
                            value.map_or_else(|| "—".into(), |value| readback.format(value)),
                        )
                        .size(27.0),
                    );
                });
            }
        });
        if self.operator_input().is_none() && !panel.readbacks.is_empty() {
            ui.label("Waiting for live inputs");
        }

        self.show_signal_stats(ui, &panel);

        let blocked = self.operator_target().err();
        ui.horizontal_wrapped(|ui| {
            for action in &panel.actions {
                let action_blocked = action
                    .unavailable
                    .as_deref()
                    .or(blocked.as_deref())
                    .or_else(|| {
                        action
                            .command
                            .as_ref()
                            .filter(|cmd| cmd.require_stable)
                            .filter(|_| self.operator_stable(&panel) != Some(true))
                            .map(|_| "Wait for a stable reading")
                    });
                if ui
                    .add_enabled(
                        action_blocked.is_none() && action.command.is_some(),
                        egui::Button::new(&action.label),
                    )
                    .on_disabled_hover_text(action_blocked.unwrap_or("Command unavailable"))
                    .clicked()
                    && let Some(command) = &action.command
                {
                    let result = self.review_operator_command(&panel, &action.label, command);
                    let result = if result.is_ok() && action.direct {
                        self.apply_operator_review(&panel)
                    } else {
                        result
                    };
                    if let Err(error) = result {
                        self.error = Some(error);
                    }
                }
            }
        });

        if panel.settings_read.is_some() || !panel.editors.is_empty() {
            self.operator_settings(ui, &panel, blocked.as_deref());
        }
        if let Some(review) = &self.operator.review {
            let mut apply = false;
            let mut cancel = false;
            egui::Window::new("Review operator change")
                .id(egui::Id::new(("operator-review", self.id)))
                .collapsible(false)
                .show(ui.ctx(), |ui| {
                    ui.strong(&review.label);
                    ui.label(format!(
                        "Adapter {} · serial {}",
                        self.device, review.identity.serial
                    ));
                    ui.monospace(format!("Current · {}", model::hex(&review.prior)));
                    ui.monospace(format!("Requested · {}", model::hex(&review.bytes)));
                    if let Some(idle) = &review.idle {
                        ui.monospace(format!("After command · {}", model::hex(idle)));
                    }
                    if let Some(command) = &review.command {
                        ui.label(format!(
                            "Hold for at least {} ms, then return to idle",
                            command.hold_ms
                        ));
                    }
                    ui.horizontal(|ui| {
                        apply = ui.button("Send reviewed change").clicked();
                        cancel = ui.button("Cancel").clicked();
                    });
                });
            if cancel {
                self.operator.review = None;
            }
            if apply && let Err(error) = self.apply_operator_review(&panel) {
                self.error = Some(error);
            }
        }
    }

    pub(super) fn set_operator_signal_window(&mut self, window_ms: u32) -> Result<(), String> {
        if !(scanner::MIN_SIGNAL_WINDOW_MS..=scanner::MAX_SIGNAL_WINDOW_MS).contains(&window_ms) {
            return Err("Signal window must be 100–10,000 ms".into());
        }
        let config = self
            .preferences
            .operator
            .as_mut()
            .and_then(|panel| panel.signal_stats.as_mut())
            .ok_or("This profile has no rolling signal statistics")?;
        if let Some(connection) = &self.connection {
            connection.set_signal_window_ms(window_ms)?;
        }
        config.window_ms = window_ms;
        Ok(())
    }

    fn show_signal_stats(&mut self, ui: &mut Ui, panel: &Panel) {
        let (Some(window), Some(readback)) = (&panel.signal_stats, panel.stats_readback()) else {
            return;
        };
        let mut window_ms = window.window_ms;
        let mut seconds = f64::from(window_ms) / 1000.0;
        let bounds = f64::from(scanner::MIN_SIGNAL_WINDOW_MS) / 1000.0
            ..=f64::from(scanner::MAX_SIGNAL_WINDOW_MS) / 1000.0;
        let live = self.operator_input().is_some();
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("{} statistics", readback.label));
                let label = ui.label("Averaging window");
                let changed = ui.add(egui::DragValue::new(&mut seconds)
                    .range(bounds).speed(0.05).min_decimals(1).max_decimals(3)
                    .suffix(" s").update_while_editing(false))
                    .labelled_by(label.id)
                    .on_hover_text("Drag to adjust or click to enter seconds. Applies to the display average and peak-to-peak.");
                let requested_ms = (seconds * 1000.0).round() as u32;
                if changed.changed() && requested_ms != window_ms {
                    match self.set_operator_signal_window(requested_ms) {
                        Ok(()) => window_ms = requested_ms,
                        Err(error) => self.error = Some(error),
                    }
                }
            });
            let stats = self.status.signal_stats
                .filter(|stats| live && stats.window_ms == window_ms);
            ui.horizontal_wrapped(|ui| {
                ui.label("Average");
                ui.monospace(stats.map_or_else(|| "—".into(), |stats| readback.format_statistic(stats.mean)));
                ui.separator();
                ui.label("Peak-to-peak").on_hover_text(
                    "Highest minus lowest reading in the window. Load changes also contribute.",
                );
                ui.monospace(stats.and_then(|stats| stats.peak_to_peak)
                    .map_or_else(|| "—".into(), |value| readback.format_statistic(value)));
                if let Some(stats) = stats {
                    ui.small(format!("{} samples", stats.samples));
                    if stats.capacity_limited {
                        ui.colored_label(AMBER, "Window limited by sample capacity");
                    } else if !stats.full_window {
                        ui.small("Filling window");
                    }
                } else if live {
                    ui.small("Updating window");
                }
            });
        });
    }

    fn operator_settings(&mut self, ui: &mut Ui, panel: &Panel, blocked: Option<&str>) {
        title(ui, "Device settings");
        if let Some(read) = &panel.settings_read {
            ui.horizontal(|ui| {
                let reading = self.operator.reading.is_some();
                let offline = !self.link_busy();
                if offline
                    && ui
                        .add_enabled(
                            self.identity_task.is_none() && !reading,
                            egui::Button::new("Read identity"),
                        )
                        .clicked()
                {
                    self.begin_identity_read();
                }
                let can_read = !reading
                    && if offline {
                        self.verified_identity.is_some()
                    } else {
                        self.operator_input().is_some() && self.status.identity.is_some()
                    };
                if ui
                    .add_enabled(can_read, egui::Button::new("Read settings"))
                    .clicked()
                    && let Err(error) = self.begin_operator_read(read, SettingsReadPurpose::Inspect)
                {
                    self.error = Some(error);
                }
                if reading {
                    ui.spinner();
                }
                if let Some(snapshot) = &self.operator.snapshot {
                    ui.ctx().request_repaint_after(Duration::from_secs(1));
                    ui.label(format!(
                        "Read {:.0} s ago",
                        snapshot.received.elapsed().as_secs_f64()
                    ));
                }
                if offline
                    && panel.output_seed.is_some()
                    && ui
                        .add_enabled(
                            self.operator.snapshot.is_some() && !reading,
                            egui::Button::new("Stage current settings"),
                        )
                        .clicked()
                    && let Err(error) = self.stage_operator_seed(panel)
                {
                    self.error = Some(error);
                }
            });
        }
        self.operator
            .drafts
            .resize_with(panel.editors.len(), String::new);
        egui::Grid::new("operator-settings")
            .striped(true)
            .show(ui, |ui| {
                if let Some(read) = &panel.settings_read {
                    for field in &read.fields {
                        let value = self
                            .operator
                            .snapshot
                            .as_ref()
                            .and_then(|snapshot| field.selection.decode(&snapshot.bytes));
                        ui.label(&field.name);
                        let edit = panel
                            .editors
                            .iter()
                            .enumerate()
                            .find(|(_, edit)| edit.readback.as_ref() == Some(&field.name));
                        let display = value.map_or_else(
                            || "—".into(),
                            |value| {
                                let raw = value.to_string();
                                edit.and_then(|(_, edit)| {
                                    edit.choices
                                        .iter()
                                        .find(|choice| choice.value.to_string() == raw)
                                })
                                .map_or(raw, |choice| choice.label.clone())
                            },
                        );
                        ui.monospace(display);
                        if let Some((index, edit)) = edit {
                            self.operator_editor(ui, panel, index, edit, blocked);
                        }
                        ui.end_row();
                    }
                }
                for (index, edit) in panel
                    .editors
                    .iter()
                    .enumerate()
                    .filter(|(_, edit)| edit.readback.is_none())
                {
                    ui.label(&edit.label);
                    ui.label("");
                    self.operator_editor(ui, panel, index, edit, blocked);
                    ui.end_row();
                }
            });
    }

    fn operator_editor(
        &mut self,
        ui: &mut Ui,
        panel: &Panel,
        index: usize,
        edit: &Editor,
        blocked: Option<&str>,
    ) {
        ui.push_id(index, |ui| {
            let draft = &mut self.operator.drafts[index];
            if edit.choices.is_empty() {
                ui.add(
                    egui::TextEdit::singleline(draft)
                        .desired_width(100.0)
                        .hint_text(format!("{}–{}", edit.min, edit.max)),
                );
            } else {
                let label = edit
                    .choices
                    .iter()
                    .find(|choice| choice.value.to_string() == *draft)
                    .map_or("Choose value", |choice| choice.label.as_str());
                egui::ComboBox::from_id_salt("choice")
                    .selected_text(label)
                    .show_ui(ui, |ui| {
                        for choice in &edit.choices {
                            ui.selectable_value(draft, choice.value.to_string(), &choice.label);
                        }
                    });
            }
            if ui
                .add_enabled(blocked.is_none(), egui::Button::new("Review change"))
                .on_disabled_hover_text(blocked.unwrap_or_default())
                .clicked()
                && let Err(error) = self.review_operator_editor(panel, index, edit)
            {
                self.error = Some(error);
            }
        });
    }
}
