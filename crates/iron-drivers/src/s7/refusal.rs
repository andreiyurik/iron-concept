use iron_domain::command::DeviceRefusal;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refusal {
    pub status: DeviceRefusal,
    pub hint: &'static str,
}

const PERMIT_ACCESS: &str = "Permit PUT/GET communication and full access for HMI in the CPU's protection settings, clear `Optimized block access` in the attributes of the data block, and download both.";
const CHECK_BLOCK: &str = "Compare the address with the offsets of the data block in the PLC project: the block is missing, is shorter than the address, or has `Optimized block access`, which must be cleared and downloaded.";

#[must_use]
pub fn of_item(code: u8) -> Option<Refusal> {
    match code {
        0x03 => Some(Refusal { status: DeviceRefusal::AccessDenied, hint: PERMIT_ACCESS }),
        0x05 => Some(Refusal { status: DeviceRefusal::AddressOutOfRange, hint: CHECK_BLOCK }),
        0x06 | 0x07 => Some(Refusal { status: DeviceRefusal::TypeNotSupported, hint: CHECK_BLOCK }),
        0x0A => Some(Refusal { status: DeviceRefusal::ObjectDoesNotExist, hint: CHECK_BLOCK }),
        _ => None,
    }
}

#[must_use]
pub fn of_job(class: u8, code: u8) -> Option<Refusal> {
    matches!((class, code), (0x81 | 0x83, 0x04)).then_some(Refusal { status: DeviceRefusal::AccessDenied, hint: PERMIT_ACCESS })
}
