#![no_std]
#![no_main]
#![deny(
    clippy::mem_forget,
    reason = "mem::forget is generally not safe to do with esp_hal types, especially those \
    holding buffers for the duration of a data transfer."
)]

const SSID: &str = "";
const PASSWORD: &str = "";

const WLED_UDP_PORT: u16 = 21324;
const WLED_IP: Ipv4Address = Ipv4Address::new(192, 168, 1, 10);
// const NUM_LEDS: usize = 59;
const NUM_LEDS: usize = 548;

// 2 buffers because the max we can send in one buffer with DRGB is 490
const NUM_BUF: usize = 2;
const LEDS_PER_BUF: usize = NUM_LEDS / NUM_BUF;
const BYTES_PER_BUF: usize = LEDS_PER_BUF * 3;

const WLED_HEADER_BYTES: usize = 4;
const WLED_BUF_LEN: usize = WLED_HEADER_BYTES + BYTES_PER_BUF;

mod effects;
mod sensor;

use core::{cell::RefCell, str::FromStr};

use critical_section::Mutex;
use defmt::{error, info};
use embassy_executor::Spawner;
use embassy_net::{
    udp::{PacketMetadata, UdpSocket},
    DhcpConfig, Ipv4Address, Runner, StackResources,
};
use embassy_time::{Duration, Timer};
use esp_hal::{
    clock::CpuClock,
    system::CpuControl,
    system::Stack,
    timer::systimer::SystemTimer,
    timer::timg::TimerGroup,
    uart::{self, Uart},
};
use esp_hal_embassy::Executor;
use esp_wifi::{
    wifi::{
        self, ClientConfiguration, Configuration, WifiController, WifiDevice, WifiEvent, WifiState,
    },
    EspWifiController,
};
use palette::Srgb;
use static_cell::StaticCell;

use crate::{
    effects::effects_task,
    sensor::{sensor_task, Target, TARGET_NUM},
};

use {esp_backtrace as _, esp_println as _};

extern crate alloc;

// This creates a default app-descriptor required by the esp-idf bootloader.
// For more information see: <https://docs.espressif.com/projects/esp-idf/en/stable/esp32/api-reference/system/app_image_format.html#application-description>
esp_bootloader_esp_idf::esp_app_desc!();

static mut APP_CORE_STACK: Stack<32768> = Stack::new();

static LED_COLOURS: Mutex<RefCell<[Srgb<u8>; NUM_LEDS]>> =
    Mutex::new(RefCell::new([Srgb::new(0, 0, 0); NUM_LEDS]));

pub static TARGETS: Mutex<RefCell<[Target; TARGET_NUM]>> =
    Mutex::new(RefCell::new([Target::new(); TARGET_NUM]));

macro_rules! mk_static {
    ($t:ty,$val:expr) => {{
        static STATIC_CELL: static_cell::StaticCell<$t> = static_cell::StaticCell::new();
        #[deny(unused_attributes)]
        let x = STATIC_CELL.uninit().write(($val));
        x
    }};
}

async fn send_wled_packets(socket: UdpSocket<'_>) {
    let endpoint = (WLED_IP, WLED_UDP_PORT);

    let mut wled_bufs: [[u8; WLED_BUF_LEN]; NUM_BUF] = [[0; WLED_BUF_LEN]; NUM_BUF];

    info!("Starting to spam pixels");

    for (i, buf) in wled_bufs.iter_mut().enumerate() {
        // DNRGB
        buf[0] = 4;
        // 4 second timeout
        buf[1] = 4;

        let start_index = (i * LEDS_PER_BUF) as u16;
        let bytes = start_index.to_be_bytes();
        buf[2] = bytes[0];
        buf[3] = bytes[1];
    }

    loop {
        critical_section::with(|cs| {
            let colours = LED_COLOURS.borrow_ref(cs);
            for i in 0..wled_bufs.len() {
                let buf = palette::cast::into_component_slice(
                    &colours[(i * LEDS_PER_BUF)..(i * LEDS_PER_BUF + LEDS_PER_BUF)],
                );
                wled_bufs[i][4..].copy_from_slice(buf);
            }
        });

        // let before = Instant::now();
        for buf in wled_bufs {
            socket.send_to(&buf, endpoint).await.unwrap();
        }
        // let elapsed = (Instant::now() - before).as_millis();
        // info!("Socket took {} ms", elapsed);
        // Timer::after(Duration::from_millis(30)).await;
    }
}

#[esp_hal_embassy::main]
async fn main(spawner: Spawner) {
    // generator version: 0.5.0

    // rtt_target::rtt_init_defmt!();

    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    esp_alloc::heap_allocator!(size: 72 * 1024);

    let systimer = SystemTimer::new(peripherals.SYSTIMER);
    // let timer0 = TimerGroup::new(peripherals.TIMG0);
    esp_hal_embassy::init(systimer.alarm0);

    info!("Embassy initialized!");

    let mut cpu_control = CpuControl::new(peripherals.CPU_CTRL);
    let mut rng = esp_hal::rng::Rng::new(peripherals.RNG);
    let timer1 = TimerGroup::new(peripherals.TIMG1);

    let esp_wifi_ctrl = &*mk_static!(
        EspWifiController<'static>,
        esp_wifi::init(timer1.timer0, rng).expect("Failed to initialize WIFI/BLE controller")
    );
    let (wifi_controller, interfaces) = esp_wifi::wifi::new(&esp_wifi_ctrl, peripherals.WIFI)
        .expect("Failed to initialize WIFI controller");

    let wifi_interface = interfaces.sta;

    let mut dhcp_config: DhcpConfig = Default::default();
    dhcp_config.hostname = Some(heapless::String::from_str("WLED-RADAR").unwrap());

    let config = embassy_net::Config::dhcpv4(dhcp_config);

    let seed = (rng.random() as u64) << 32 | rng.random() as u64;

    // Init network stack
    let (stack, runner) = embassy_net::new(
        wifi_interface,
        config,
        mk_static!(StackResources<3>, StackResources::<3>::new()),
        seed,
    );

    spawner.spawn(connection(wifi_controller)).ok();
    spawner.spawn(net_task(runner)).ok();

    loop {
        if stack.is_link_up() {
            break;
        }
        Timer::after(Duration::from_millis(500)).await;
    }

    info!("Waiting to get IP address...");
    loop {
        stack.wait_config_up().await;
        if let Some(config) = stack.config_v4() {
            info!("Got IP: {}", config.address);
            break;
        }
        Timer::after(Duration::from_millis(500)).await;
    }

    let _guard = cpu_control
        .start_app_core(unsafe { &mut *(&raw mut APP_CORE_STACK) }, move || {
            let uart_config = uart::Config::default().with_baudrate(460800);
            let uart = Uart::new(peripherals.UART0, uart_config)
                .expect("Could not create UART")
                .with_rx(peripherals.GPIO1)
                .with_tx(peripherals.GPIO2)
                .into_async();

            static EXECUTOR: StaticCell<Executor> = StaticCell::new();
            let executor = EXECUTOR.init(Executor::new());
            executor.run(|spawner| {
                spawner
                    .spawn(sensor_task(uart))
                    .expect("Could not spawn the sensor task");
                spawner
                    .spawn(effects_task())
                    .expect("Could not spawn the effects task");
            });
        })
        .expect("Could not start APP core");

    let mut rx_buffer = [0; 1024];
    let mut tx_buffer = [0; 8192];

    let mut rx_metadata = [PacketMetadata::EMPTY; 16];
    let mut tx_metadata = [PacketMetadata::EMPTY; 16];

    let mut socket = UdpSocket::new(
        stack,
        &mut rx_metadata,
        &mut rx_buffer,
        &mut tx_metadata,
        &mut tx_buffer,
    );

    socket.bind(1234).unwrap();

    send_wled_packets(socket).await;
}

#[embassy_executor::task]
async fn connection(mut controller: WifiController<'static>) {
    info!("start connection task");
    // info!("Device capabilities: {:?}", controller.capabilities());

    loop {
        match wifi::wifi_state() {
            WifiState::StaConnected => {
                // wait until we're no longer connected
                controller.wait_for_event(WifiEvent::StaDisconnected).await;
                Timer::after(Duration::from_millis(5000)).await
            }
            _ => {}
        }
        if !matches!(controller.is_started(), Ok(true)) {
            let client_config = Configuration::Client(ClientConfiguration {
                ssid: SSID.into(),
                password: PASSWORD.into(),
                ..Default::default()
            });
            controller.set_configuration(&client_config).unwrap();
            info!("Starting wifi");
            controller.start_async().await.unwrap();
            info!("Wifi started!");
        }
        info!("About to connect...");

        match controller.connect_async().await {
            Ok(_) => info!("Wifi connected!"),
            Err(e) => {
                error!("Failed to connect to wifi: {}", e);
                Timer::after(Duration::from_millis(5000)).await
            }
        }
    }
}

#[embassy_executor::task]
async fn net_task(mut runner: Runner<'static, WifiDevice<'static>>) {
    runner.run().await
}
