//! Bluetooth: the chip's packets, the kernel's management of its controller, and the keyboard the device is to a computer (HID over GATT).

pub(crate) mod att;
pub mod hci;
pub(crate) mod keys;
pub(crate) mod mgmt;
