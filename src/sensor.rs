use embassy_time::{Duration, Timer};
use esp_hal::{uart::Uart, Async};
use defmt::{info, error};

use crate::TARGETS;

pub const TARGET_NUM: usize = 3;

const PACKET_SIZE: usize = 30;
const TARGET_SIZE: usize = 8;

#[derive(Clone, Copy)]
pub struct Target {
    pub x: i16,
    pub y: i16,
    pub speed: i16,
    pub distance_resolution: u16,
}

impl Target {
    pub const fn new() -> Self {
        Target {
            x: 0,
            y: 0,
            speed: 0,
            distance_resolution: 0,
        }
    }
}

fn signed_from_weird_signed(b1: u8, b2: u8) -> i16 {
    // Positive
    if b2 & 0x80 != 0 {
        // Clear the sign bit
        i16::from_le_bytes([b1, b2 - 0x80])
    } else {
        -i16::from_le_bytes([b1, b2])
    }
}

#[embassy_executor::task]
pub async fn sensor_task(mut uart: Uart<'static, Async>) {
    let mut buf: [u8; 2048] = [0; 2048];

    let mut targets = [Target::new(); TARGET_NUM];

    loop {
        // Wait for the header
        let len = match uart.read_async(&mut buf).await {
            Ok(len) => len,
            Err(err) => {
                error!("Uart Error ({})", err);
                continue;
            }
        };

        for i in 0..len {
            if i + PACKET_SIZE <= len {
                // Check that the header matches
                if buf[i..(i + 4)] == [0xaa, 0xff, 0x03, 0x00] {
                    // Check that the end of frame matches
                    let end = &buf[(i + PACKET_SIZE - 2)..(i + PACKET_SIZE)];
                    if end != [0x55, 0xcc] {
                        error!("Radar end of frame mismatch: {:?}", end);
                        continue;
                    }

                    let targets_buf = &buf[(i + 4)..(i + 4 + TARGET_NUM * TARGET_SIZE)];

                    for n in 0..TARGET_NUM {
                        let target =
                            &targets_buf[(n * TARGET_SIZE)..(n * TARGET_SIZE + TARGET_SIZE)];

                        targets[n] = Target {
                            x: signed_from_weird_signed(target[0], target[1]),
                            y: signed_from_weird_signed(target[2], target[3]),
                            speed: signed_from_weird_signed(target[4], target[5]),
                            distance_resolution: u16::from_le_bytes([target[6], target[7]]),
                        };
                        // let t = targets[n];
                        // info!(
                        //     "i: {} [Target {}] x: {} mm y: {} mm speed: {} cm/s res: {} mm",
                        //     i, n, t.x, t.y, t.speed, t.distance_resolution
                        // );
                    }

                    critical_section::with(|cs| {
                        let mut global_targets = TARGETS.borrow_ref_mut(cs);
                        *global_targets = targets;
                    });
                }
            }
        }
    }
}
