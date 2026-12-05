//! Attribute names shared by the browser and fixed object inspections.

use super::{
    ASSEMBLY_CLASS, CONNECTION_MANAGER_CLASS, DLR_CLASS, ETHERNET_LINK_CLASS, FILE_OBJECT_CLASS,
    LLDP_DATA_TABLE_CLASS, LLDP_MANAGEMENT_CLASS, PORT_OBJECT_CLASS, QOS_CLASS,
    TCPIP_INTERFACE_CLASS, TIME_SYNC_CLASS, assembly_info, class_info, dlr_info, file_object,
    link_info, lldp_management, lldp_neighbor, manager_info, object_list, port_info, qos_info,
    tcpip_info, time_sync,
};

const IDENTITY_ATTRIBUTES: &[(u32, &str)] = &[
    (1, "Vendor ID"),
    (2, "Device type"),
    (3, "Product code"),
    (4, "Revision"),
    (5, "Status"),
    (6, "Serial number"),
    (7, "Product name"),
];

/// Common attribute choices for a CIP object. Device support is determined by its reply.
pub fn known_attributes(class: u32, instance: u32) -> &'static [(u32, &'static str)] {
    match (class, instance) {
        (FILE_OBJECT_CLASS, 0) => file_object::CLASS_ATTRIBUTES,
        (_, 0) => class_info::ATTRIBUTES,
        (1, _) => IDENTITY_ATTRIBUTES,
        (object_list::MESSAGE_ROUTER_CLASS, _) => object_list::ATTRIBUTES,
        (ASSEMBLY_CLASS, _) => assembly_info::ATTRIBUTES,
        (FILE_OBJECT_CLASS, _) => file_object::INSTANCE_ATTRIBUTES,
        (CONNECTION_MANAGER_CLASS, _) => manager_info::COUNTERS,
        (QOS_CLASS, _) => qos_info::ATTRIBUTES,
        (super::PARAMETER_CLASS, _) => super::parameter_info::ATTRIBUTES,
        (super::PARAMETER_GROUP_CLASS, _) => super::parameter_group::ATTRIBUTES,
        (PORT_OBJECT_CLASS, _) => port_info::INSTANCE,
        (TCPIP_INTERFACE_CLASS, _) => tcpip_info::ATTRIBUTES,
        (ETHERNET_LINK_CLASS, _) => link_info::ATTRIBUTES,
        (LLDP_DATA_TABLE_CLASS, _) => lldp_neighbor::ATTRIBUTES,
        (LLDP_MANAGEMENT_CLASS, _) => lldp_management::ATTRIBUTES,
        (DLR_CLASS, _) => dlr_info::ATTRIBUTES,
        (TIME_SYNC_CLASS, _) => time_sync::ATTRIBUTES,
        _ => &[],
    }
}
