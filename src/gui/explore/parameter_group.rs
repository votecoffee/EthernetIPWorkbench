use super::{
    AMBER, Explorer, Ipv4Addr, Response, Route, Ui, batch, egui, explicit, show_reply_payload,
};
use explicit::{ParameterGroupMember, ParameterGroupPage, ParameterGroupSnapshot};

pub(super) enum Report {
    Page(ParameterGroupPage),
    All(ParameterGroupSnapshot),
}

enum Action {
    Select(u16),
    Next(u16),
}

impl Report {
    fn target(&self) -> (Ipv4Addr, Ipv4Addr, u32, Option<&Route>) {
        match self {
            Self::Page(page) => (
                page.batch.adapter_or_bridge,
                page.batch.local_ip,
                page.instance,
                page.route.as_ref(),
            ),
            Self::All(group) => (
                group.adapter_or_bridge,
                group.local_ip,
                group.instance,
                group.route.as_ref(),
            ),
        }
    }
}

impl Explorer {
    pub(super) fn read_parameter_group(&mut self, adapter: &str, local: Option<Ipv4Addr>) {
        match self.inspection_request(adapter, local, &self.instance) {
            Ok((adapter, local, instance, route)) if self.parameter_group_all => {
                self.start(move || {
                    explicit::read_parameter_group_all(adapter, local, instance, route)
                        .map(|group| Response::ParameterGroup(Report::All(group)))
                })
            }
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
                .map(|page| Response::ParameterGroup(Report::Page(page)))
        });
    }

    pub(super) fn show_parameter_group(
        &mut self,
        ui: &mut Ui,
        adapter: &str,
        local: Option<Ipv4Addr>,
    ) {
        let Some(report) = &self.parameter_group else {
            return;
        };
        let (group_ip, group_local, instance, group_route) = report.target();
        let matches_target =
            self.inspection_target(adapter, local)
                .is_ok_and(|(adapter, local, route)| {
                    (adapter, local, route.as_ref()) == (group_ip, group_local, group_route)
                });
        match show(ui, report, matches_target && !self.busy()) {
            Some(Action::Select(instance)) => self.load_preset(
                "Parameter value",
                explicit::PARAMETER_CLASS,
                u32::from(instance),
                1,
            ),
            Some(Action::Next(after)) => self.load_parameter_group(
                group_ip,
                group_local,
                instance,
                after,
                group_route.cloned(),
            ),
            None => {}
        }
    }
}

fn show(ui: &mut Ui, report: &Report, can_use: bool) -> Option<Action> {
    let (adapter, local, instance, route) = report.target();
    egui::CollapsingHeader::new(format!("Parameter group {instance}"))
        .default_open(true)
        .show(ui, |ui| {
            ui.small(format!("{adapter} · Local NIC {local}"));
            if let Some(route) = route {
                ui.small(format!("Route {route}"));
            }
            match report {
                Report::Page(page) => show_page(ui, page, can_use),
                Report::All(group) => show_all(ui, group, can_use).map(Action::Select),
            }
        })
        .body_returned
        .flatten()
}

fn show_page(ui: &mut Ui, page: &ParameterGroupPage, can_use: bool) -> Option<Action> {
    if let Some(name) = page.name().filter(|name| !name.is_empty()) {
        ui.label(name);
    }
    if let Some(count) = page.declared_members() {
        ui.small(format!("{count} reported members"));
        if count < page.after {
            ui.label(
                "Member count is below this page's cursor. Read the group again to start over.",
            );
        }
    }
    let members: Vec<_> = page.members().collect();
    let mut action =
        member_list(ui, page.instance, Some(page.after), &members, can_use).map(Action::Select);
    if let Some(after) = page.next_after()
        && ui
            .add_enabled(can_use, egui::Button::new("Next members"))
            .clicked()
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
    action
}

fn show_all(ui: &mut Ui, report: &ParameterGroupSnapshot, can_use: bool) -> Option<u16> {
    ui.small("Get_Attributes_All");
    let selected = match report.decoded() {
        Ok(Some(group)) => {
            if !group.name.is_empty() {
                ui.label(&group.name);
            }
            ui.small(format!("{} reported members", group.members.len()));
            member_list(ui, report.instance, None, &group.members, can_use)
        }
        Ok(None) => None,
        Err(error) => {
            ui.colored_label(AMBER, error);
            None
        }
    };
    match report.reply() {
        Ok(bytes) => {
            ui.collapsing("Parameter group reply bytes", |ui| {
                show_reply_payload(ui, bytes, &Ok(None))
            });
        }
        Err(error) => {
            ui.colored_label(AMBER, error.to_string());
        }
    }
    selected
}

fn member_list(
    ui: &mut Ui,
    instance: u32,
    after: Option<u16>,
    members: &[ParameterGroupMember],
    can_use: bool,
) -> Option<u16> {
    let mut selected = None;
    let height = ui.spacing().interact_size.y;
    egui::ScrollArea::vertical()
        .id_salt(("parameter-group-members", instance, after))
        .max_height(180.0)
        .show_rows(ui, height, members.len(), |ui, rows| {
            for index in rows {
                let member = &members[index];
                let label = format!("{} · Parameter {}", member.slot, member.parameter_instance);
                if ui.add_enabled(can_use, egui::Button::new(label)).clicked() {
                    selected = Some(member.parameter_instance);
                }
            }
        });
    selected
}
