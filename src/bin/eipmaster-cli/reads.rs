use assembly_scanner::{
    explicit::{
        Class3Size, ReadPath, Reader, Route, SavedRead, SavedReadMode, SavedReadOptions,
        SavedReadSizes, plan_saved_read_packets_with_reply_size, read_reply_document,
        run_saved_reads_with_reply_size,
    },
    model::Selection,
};
use std::net::Ipv4Addr;

pub(super) fn single(
    adapter: Ipv4Addr,
    local: Ipv4Addr,
    path: ReadPath,
    route: Option<&Route>,
    selection: Option<Selection>,
) -> Result<bool, String> {
    path.validate()?;
    let mut reader = Reader::connect(adapter, local).map_err(|error| error.to_string())?;
    let reply = reader.read_request(path, route);
    drop(reader);
    let document = read_reply_document(adapter, path, route, selection, reply.as_deref())?;
    println!(
        "{}",
        serde_json::to_string_pretty(&document).map_err(|error| error.to_string())?
    );
    Ok(reply.is_ok())
}

pub(super) fn show_packet_plan(
    reads: &[SavedRead],
    mode: SavedReadMode,
    sizes: SavedReadSizes,
    reply_size: Class3Size,
) -> Result<bool, String> {
    let plan = plan_saved_read_packets_with_reply_size(reads, mode, sizes, reply_size)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&plan).map_err(|error| error.to_string())?
    );
    Ok(true)
}

pub(super) fn all(
    adapter: Ipv4Addr,
    local: Ipv4Addr,
    reads: Vec<SavedRead>,
    mode: SavedReadMode,
    options: SavedReadOptions,
    reply_size: Class3Size,
) -> Result<bool, String> {
    let report = run_saved_reads_with_reply_size(adapter, local, reads, mode, options, reply_size)?;
    println!("{}", report.report_json()?);
    Ok(report.is_complete())
}
