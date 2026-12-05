use super::{Explorer, Ipv4Addr, ParameterGroupPage, Response, Route, Ui, batch, egui, explicit};

enum Action {
    Select(u16),
    Next(u16),
}

impl Explorer {
    pub(super) fn read_parameter_group(&mut self, adapter: &str, local: Option<Ipv4Addr>) {
        match self.inspection_request(adapter, local, &self.instance) {
            Ok((adapter, local, instance, route)) => {
                self.load_parameter_group(adapter, local, instance, 0, route)
            }
            Err(error) => self.notice = Some(error),
        }
    }

    fn load_parameter_group(
        &mut self,
        adapter: Ipv4Addr,
        local: Ipv4Addr,
        instance: u32,
        after: u16,
        route: Option<Route>,
    ) {
        self.start(move || {
            explicit::read_parameter_group(adapter, local, instance, after, route)
                .map(Response::ParameterGroup)
        });
    }

    pub(super) fn show_parameter_group(
        &mut self,
        ui: &mut Ui,
        adapter: &str,
        local: Option<Ipv4Addr>,
    ) {
        let Some(page) = &self.parameter_group else {
            return;
        };
        let matches_target =
            self.inspection_target(adapter, local)
                .is_ok_and(|(adapter, local, route)| {
                    (adapter, local, route.as_ref())
                        == (
                            page.batch.adapter_or_bridge,
                            page.batch.local_ip,
                            page.route.as_ref(),
                        )
                });
        match show(ui, page, matches_target && !self.busy()) {
            Some(Action::Select(instance)) => self.load_preset(
                "Parameter value",
                explicit::PARAMETER_CLASS,
                u32::from(instance),
                1,
            ),
            Some(Action::Next(after)) => self.load_parameter_group(
                page.batch.adapter_or_bridge,
                page.batch.local_ip,
                page.instance,
                after,
                page.route.clone(),
            ),
            None => {}
        }
    }
}

fn show(ui: &mut Ui, page: &ParameterGroupPage, can_use: bool) -> Option<Action> {
    let mut action = None;
    egui::CollapsingHeader::new(format!("Parameter group {}", page.instance))
        .default_open(true)
        .show(ui, |ui| {
            ui.small(format!("{} · Local NIC {}", page.batch.adapter_or_bridge, page.batch.local_ip));
            if let Some(route) = &page.route {
                ui.small(format!("Route {route}"));
            }
            if let Some(name) = page.name().filter(|name| !name.is_empty()) {
                ui.label(name);
            }
            if let Some(count) = page.declared_members() {
                ui.small(format!("{count} reported members"));
                if count < page.after {
                    ui.label("Member count is below this page's cursor. Read the group again to start over.");
                }
            }
            let members: Vec<_> = page.members().collect();
            let height = ui.spacing().interact_size.y;
            egui::ScrollArea::vertical()
                .id_salt(("parameter-group-members", page.instance, page.after))
                .max_height(180.0)
                .show_rows(ui, height, members.len(), |ui, rows| {
                    for index in rows {
                        let member = &members[index];
                        let label = format!("{} · Parameter {}", member.slot, member.parameter_instance);
                        if ui.add_enabled(can_use, egui::Button::new(label)).clicked() {
                            action = Some(Action::Select(member.parameter_instance));
                        }
                    }
                });
            if let Some(after) = page.next_after()
                && ui.add_enabled(can_use, egui::Button::new("Next members")).clicked()
            {
                action = Some(Action::Next(after));
            }
            if !page.is_usable() {
                ui.label("Some group information is unavailable. Review the replies.");
            }
            ui.collapsing("Parameter group replies", |ui| {
                for row in &page.batch.results {
                    ui.push_id(row.request.path.attribute, |ui| batch::show_result(ui, row));
                }
            });
        });
    action
}
