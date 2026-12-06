use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::time::{Duration, Instant};

use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_Device_Interface_List_SizeW,
    CM_Get_Device_Interface_ListW, CR_SUCCESS,
};
use windows::Win32::Devices::HumanInterfaceDevice::GUID_DEVINTERFACE_HID;
use windows::Win32::UI::Input::XboxController::{XINPUT_STATE, XUSER_MAX_COUNT};
use windows::core::PCWSTR;

const BLE_HID_SERVICE: &str = "{00001812-0000-1000-8000-00805f9b34fb}";
const MOTOR_BITS: [u8; 4] = [0x02, 0x01, 0x08, 0x04];
const MOTOR_REFRESH: Duration = Duration::from_millis(100);

pub(super) struct BluetoothXbox {
    writer: File,
    xinput_slot: u32,
    levels: [u16; 4],
    last_write: Instant,
}

impl BluetoothXbox {
    pub(super) fn open() -> Option<Self> {
        // Windows exposes a combined trigger axis on this Bluetooth HID collection.
        // XInput supplies two independent axes; use the HID handle only for output.
        let mut slots = (0..XUSER_MAX_COUNT).filter(|slot| read_triggers(*slot).is_some());
        let xinput_slot = slots.next()?;
        if slots.next().is_some() {
            return None; // This HID collection cannot be matched unambiguously to an XInput slot.
        }
        let mut len = 0;
        let flags = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
        if unsafe { CM_Get_Device_Interface_List_SizeW(&mut len, &GUID_DEVINTERFACE_HID, PCWSTR::null(), flags) } != CR_SUCCESS {
            return None;
        }
        let mut paths = vec![0; len as usize];
        if unsafe { CM_Get_Device_Interface_ListW(&GUID_DEVINTERFACE_HID, PCWSTR::null(), &mut paths, flags) } != CR_SUCCESS {
            return None;
        }
        let mut xbox_paths = paths
            .split(|&ch| ch == 0)
            .map(String::from_utf16_lossy)
            .filter(|path| is_xbox_ble_path(path));
        let path = xbox_paths.next()?;
        if xbox_paths.next().is_some() {
            return None;
        }
        const SHARE_READ_WRITE: u32 = 3;
        let writer = OpenOptions::new().write(true).share_mode(SHARE_READ_WRITE).open(path).ok()?;
        Some(Self { writer, xinput_slot, levels: [0; 4], last_write: Instant::now() })
    }

    pub(super) fn trigger_positions(&self) -> Option<[f64; 2]> {
        read_triggers(self.xinput_slot)
    }

    pub(super) fn write(&mut self, levels: [u16; 4]) -> io::Result<()> {
        let refresh = self.last_write.elapsed() >= MOTOR_REFRESH;
        if let Some(report) = rumble_report(self.levels, levels, refresh) {
            self.writer.write_all(&report)?;
            self.levels = levels;
            self.last_write = Instant::now();
        }
        Ok(())
    }
}

impl Drop for BluetoothXbox {
    fn drop(&mut self) {
        let _ = self.write([0; 4]);
    }
}

fn is_xbox_ble_path(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    path.contains(BLE_HID_SERVICE)
        && ["0b13", "0b05", "0b22", "0b20", "02fd", "0b21"]
            .iter()
            .any(|pid| path.contains(&format!("vid_045e&pid_{pid}&")))
}

fn read_triggers(slot: u32) -> Option<[f64; 2]> {
    let mut state = XINPUT_STATE::default();
    if unsafe { crate::xinput::xinput_get_state(slot, &mut state) } != 0 {
        return None;
    }
    Some([state.Gamepad.bLeftTrigger, state.Gamepad.bRightTrigger].map(|value| f64::from(value) / 255.0))
}


fn rumble_report(previous: [u16; 4], levels: [u16; 4], refresh: bool) -> Option<[u8; 9]> {
    let encode = |level: u16| {
        ((u32::from(level) * 100 + u32::from(u16::MAX) / 2) / u32::from(u16::MAX)) as u8
    };
    let previous = previous.map(encode);
    let levels = levels.map(encode);
    let mut mask = 0;
    for (index, bit) in MOTOR_BITS.into_iter().enumerate() {
        if (levels[index] != previous[index]) || (refresh && levels[index] != 0) {
            mask |= bit;
        }
    }
    if mask == 0 {
        return None;
    }
    let [left, right, lt, rt] = levels;
    // A short hardware timeout also stops the motors after RF loss or process termination.
    Some([0x03, mask, lt, rt, left, right, 25, 0, 0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bluetooth_reports_update_only_the_active_or_released_motors() {
        let lt = 13_107;
        let rt = 32_768;
        assert_eq!(rumble_report([0; 4], [0, 0, lt, rt], false), Some([3, 12, 20, 50, 0, 0, 25, 0, 0]));
        assert_eq!(rumble_report([0, 0, lt, rt], [0, 0, 0, rt], false).unwrap()[1], 8);
        assert_eq!(rumble_report([0, 0, 0, rt], [0, 0, 0, rt], true).unwrap()[1], 4);
        assert_eq!(rumble_report([0; 4], [0; 4], true), None);
        assert_eq!(rumble_report([0; 4], [lt, rt, 0, 0], false).unwrap()[1], 3);
        assert_eq!(rumble_report([0, 0, lt, rt], [0, 0, lt + 1, rt], false), None);
    }

    #[test]
    #[ignore = "requires a paired Xbox Bluetooth controller"]
    fn opens_real_xbox_bluetooth_interface() {
        let pad = BluetoothXbox::open().expect("expected an Xbox Bluetooth controller");
        let positions = pad.trigger_positions().expect("read request must be accepted");
        assert!(positions.into_iter().all(|v| (0.0..=1.0).contains(&v)));
    }
}
