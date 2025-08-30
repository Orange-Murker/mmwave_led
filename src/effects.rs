use embassy_time::{Duration, Timer};
use libm::floorf;
use palette::{rgb::Rgb, Hsl, IntoColor, ShiftHue, Srgb};

use crate::{sensor::TARGET_NUM, LED_COLOURS, TARGETS};

const HUE_SHIFT_PER_LED: f32 = 3.0;

const BASE_LIGHTNESS: f32 = 0.1;
// 0.5 is max
const MAX_LIGHTNESS: f32 = 0.5;

// Higher means less smoothing
const ALPHA: f32 = 0.9;

// Positioning
const TOP_LEDS_START: usize = 206;
const TOP_LEDS: usize = 133;

const INPUT_START: f32 = 866.0;
const INPUT_END: f32 = -1006.0;
const OUTPUT_START: f32 = 0.0;
const OUTPUT_END: f32 = (TOP_LEDS - 1) as f32;

const SLOPE: f32 = (OUTPUT_END - OUTPUT_START) / (INPUT_END - INPUT_START);

#[embassy_executor::task]
pub async fn effects_task() {
    let mut hue_start = 0.0;
    let mut previous_avg_target_speed = 0.0;

    loop {
        let targets = critical_section::with(|cs| *TARGETS.borrow_ref_mut(cs));

        let avg_target_speed =
            targets.iter().map(|x| x.speed as f32).sum::<f32>() / TARGET_NUM as f32;

        // Exponential moving average
        let smooth_speed = (ALPHA * avg_target_speed) + (1.0 - ALPHA) * previous_avg_target_speed;

        let addition = smooth_speed.abs() / 50.0;
        // info!("Addition {}", addition);

        let lightness = BASE_LIGHTNESS + addition;
        let clamped_lightness = lightness.clamp(0.0, MAX_LIGHTNESS);

        let mut col = Hsl::new_srgb(hue_start, 1.0, clamped_lightness);
        critical_section::with(|cs| {
            let mut colours = LED_COLOURS.borrow_ref_mut(cs);

            // Rainbow
            for colour in colours.as_mut_slice() {
                col = col.shift_hue(HUE_SHIFT_PER_LED);
                let c: Srgb = col.into_color();
                *colour = c.into();
            }

            // Clear
            colours[TOP_LEDS_START..TOP_LEDS_START + TOP_LEDS]
                .copy_from_slice(&[Srgb::new(0, 0, 0); TOP_LEDS]);

            for target in targets {
                if target.y < 4000 {
                    let x = target.x as f32;
                    let pos = OUTPUT_START
                        + floorf(SLOPE * (x - INPUT_START) + 0.5).clamp(OUTPUT_START, OUTPUT_END);

                    let fill_start = (pos - 2.0).clamp(OUTPUT_START, OUTPUT_END) as usize;
                    let fill_end = (pos + 2.0).clamp(OUTPUT_START, OUTPUT_END) as usize;
                    for i in fill_start..=fill_end {
                        colours[TOP_LEDS_START + i] = Rgb::new(255, 255, 255);
                    }
                }
            }

            // info!("Position x {} y {}", targets[0].x, targets[0].y);
        });

        hue_start = (hue_start + HUE_SHIFT_PER_LED) % 360.0;
        previous_avg_target_speed = avg_target_speed;

        Timer::after(Duration::from_millis(30)).await;
    }
}
