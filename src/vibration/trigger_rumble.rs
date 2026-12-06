use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use windows::Gaming::Input::{Gamepad, GamepadVibration, RawGameController};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};

use super::bluetooth_xbox::BluetoothXbox;
use super::core::{invalidate_xinput_write_cache, send_vibration, send_vibration_force_zero};
use crate::config::{TriggerMotorConfig, TriggerRumbleMode};
use crate::state::AppState;

const MICROSOFT_VENDOR_ID: u16 = 0x045e;
const PRESS_THRESHOLD: f64 = 0.08;
const RELEASE_THRESHOLD: f64 = 0.04;
const DEVICE_SCAN_INTERVAL: Duration = Duration::from_millis(500);
const MOTOR_REFRESH_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Default)]
struct TriggerMotor {
    mode: TriggerRumbleMode,
    pressed: bool,
    until: Option<Instant>,
}

impl TriggerMotor {
    fn level(&mut self, now: Instant, position: f64, config: TriggerMotorConfig) -> u16 {
        let strength = config.effective_strength();
        if strength == 0 {
            *self = Self::default();
            return 0;
        }
        if self.mode != config.mode {
            *self = Self { mode: config.mode, ..Self::default() };
        }
        let threshold = if self.pressed { RELEASE_THRESHOLD } else { PRESS_THRESHOLD };
        let pressed = position >= threshold;
        let active = match config.mode {
            TriggerRumbleMode::Hold => {
                if pressed {
                    self.until = None;
                } else if self.pressed {
                    self.until = Some(now + Duration::from_millis(u64::from(config.release_ms.min(1000))));
                }
                pressed || self.until.is_some_and(|end| now < end)
            }
            TriggerRumbleMode::Pulse => {
                if pressed && !self.pressed {
                    self.until = Some(now + Duration::from_millis(u64::from(config.pulse_ms.clamp(40, 1000))));
                }
                self.until.is_some_and(|end| now < end)
            }
        };
        self.pressed = pressed;
        if active { (u32::from(u16::MAX) * strength / 100) as u16 } else { 0 }
    }
}

struct WinRt;

impl WinRt {
    fn initialize() -> windows::core::Result<Self> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
        Ok(Self)
    }
}

impl Drop for WinRt {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

#[derive(Default)]
pub(super) struct TriggerOutput {
    bluetooth: Option<BluetoothXbox>,
    next_bluetooth_scan: Option<Instant>,
    motors: [TriggerMotor; 2],
    pad: Option<Gamepad>,
    last_levels: [u16; 4],
    last_write: Option<Instant>,
    next_scan: Option<Instant>,
    apartment: Option<WinRt>,
}

impl TriggerOutput {
    pub(super) fn write(&mut self, state: &AppState, left: u16, right: u16) {
        let config = *crate::util::read_guard(&state.trigger_rumble_config);
        let configs = [config.left, config.right];
        let enabled = configs.iter().any(|side| side.effective_strength() > 0);
        let allowed = enabled && state.trigger_rumble_allowed();
        state.trigger_rumble_waiting_game.store(enabled && !allowed, Relaxed);

        let grip = [left, right];
        let connected = if allowed {
            self.write_xbox(grip, configs, Instant::now())
        } else {
            self.stop();
            false
        };
        state.trigger_rumble_connected.store(connected, Relaxed);
        if !connected {
            send_vibration(left, right);
        }
    }

    fn write_xbox(&mut self, [left, right]: [u16; 2], [lt, rt]: [TriggerMotorConfig; 2], now: Instant) -> bool {
        if self.bluetooth.is_none() && self.next_bluetooth_scan.is_none_or(|end| now >= end) {
            self.next_bluetooth_scan = Some(now + DEVICE_SCAN_INTERVAL);
            if let Some(pad) = BluetoothXbox::open() {
                self.detach_wgi();
                self.motors = Default::default();
                send_vibration_force_zero();
                invalidate_xinput_write_cache();
                self.bluetooth = Some(pad);
            }
        }
        if let Some(pad) = &mut self.bluetooth {
            if let Some([left_axis, right_axis]) = pad.trigger_positions() {
                let levels = [
                    left,
                    right,
                    self.motors[0].level(now, left_axis, lt),
                    self.motors[1].level(now, right_axis, rt),
                ];
                if pad.write(levels).is_ok() {
                    return true;
                }
            }
            self.bluetooth = None;
            self.motors = Default::default();
            self.next_bluetooth_scan = Some(now + DEVICE_SCAN_INTERVAL);
        }

        if self.next_scan.is_none_or(|deadline| now >= deadline) {
            self.next_scan = Some(now + DEVICE_SCAN_INTERVAL);
            if self.apartment.is_none() {
                self.apartment = WinRt::initialize().ok();
            }
            if self.apartment.is_none() {
                return false;
            }
            let first_pad = Gamepad::Gamepads().ok().and_then(|pads| {
                let mut first = None;
                for index in 0..pads.Size().ok()? {
                    let Ok(pad) = pads.GetAt(index) else { continue };
                    if self.pad.as_ref() == Some(&pad) {
                        return Some(pad);
                    }
                    if first.is_none() && is_xbox(&pad) {
                        first = Some(pad);
                    }
                }
                first
            });
            if first_pad != self.pad {
                self.detach_wgi();
                self.pad = first_pad;
                self.motors = Default::default();
                if self.pad.is_some() {
                    send_vibration_force_zero();
                    invalidate_xinput_write_cache();
                }
            }
        }

        let Some(pad) = &self.pad else { return false };
        let Ok(reading) = pad.GetCurrentReading() else {
            self.detach_wgi();
            return false;
        };
        let levels = [
            left,
            right,
            self.motors[0].level(now, reading.LeftTrigger, lt),
            self.motors[1].level(now, reading.RightTrigger, rt),
        ];
        let refresh = levels != [0; 4]
            && self.last_write.is_some_and(|time| now.duration_since(time) >= MOTOR_REFRESH_INTERVAL);
        if levels != self.last_levels || refresh {
            if pad.SetVibration(vibration(levels)).is_err() {
                self.detach_wgi();
                return false;
            }
            self.last_levels = levels;
            self.last_write = Some(now);
        }
        true
    }

    fn detach_wgi(&mut self) {
        if let Some(pad) = self.pad.take() {
            if self.last_levels != [0; 4] {
                let _ = pad.SetVibration(GamepadVibration::default());
            }
            self.last_levels = [0; 4];
            self.last_write = None;
        }
    }

    pub(super) fn stop(&mut self) {
        self.bluetooth = None;
        self.detach_wgi();
        self.motors = Default::default();
        self.next_scan = None;
        self.next_bluetooth_scan = None;
    }
}

impl Drop for TriggerOutput {
    fn drop(&mut self) {
        self.stop();
    }
}

fn is_xbox(pad: &Gamepad) -> bool {
    RawGameController::FromGameController(pad)
        .and_then(|controller| controller.HardwareVendorId())
        .is_ok_and(|vendor| vendor == MICROSOFT_VENDOR_ID)
}

fn vibration([left, right, lt, rt]: [u16; 4]) -> GamepadVibration {
    let normalize = |value| f64::from(value) / f64::from(u16::MAX);
    GamepadVibration {
        LeftMotor: normalize(left),
        RightMotor: normalize(right),
        LeftTrigger: normalize(lt),
        RightTrigger: normalize(rt),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hold_tails_are_independent_and_zero_means_immediate_stop() {
        let now = Instant::now();
        let mut left = TriggerMotor::default();
        let mut right = TriggerMotor::default();
        let lt = TriggerMotorConfig { enabled: true, strength: 40, release_ms: 70, ..Default::default() };
        let rt = TriggerMotorConfig { enabled: true, strength: 80, ..Default::default() };
        let output = vibration([u16::MAX, 0, left.level(now, 0.5, lt), right.level(now, 0.5, rt)]);
        assert_eq!(output.LeftMotor, 1.0);
        assert_eq!(output.LeftTrigger, 0.4);
        assert_eq!(output.RightTrigger, 0.8);
        assert_eq!(right.level(now, 0.0, rt), 0);
        assert_ne!(left.level(now, 0.0, lt), 0);
        assert_eq!(left.level(now + Duration::from_millis(70), 0.0, lt), 0);
    }

    #[test]
    fn pulse_fires_once_per_press_and_can_finish_after_release() {
        let now = Instant::now();
        let mut motor = TriggerMotor::default();
        let config = TriggerMotorConfig {
            enabled: true, mode: TriggerRumbleMode::Pulse, pulse_ms: 120, ..Default::default()
        };
        let later = |ms| now + Duration::from_millis(ms);
        assert_ne!(motor.level(now, 0.5, config), 0);
        assert_ne!(motor.level(later(65), 0.05, config), 0);
        assert_eq!(motor.level(later(130), 0.5, config), 0);
        assert_eq!(motor.level(later(160), 0.5, config), 0);
        assert_eq!(motor.level(later(180), 0.0, config), 0);
        assert_ne!(motor.level(later(200), 0.5, config), 0);
        assert_ne!(motor.level(later(220), 0.0, config), 0);
        assert_eq!(motor.level(later(320), 0.0, config), 0);
    }
}
