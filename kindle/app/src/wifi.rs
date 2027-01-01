//! Gets something from the internet, with Wi-Fi on only for that long.

use std::io::ErrorKind;
use std::path::Path;
use std::sync::OnceLock;
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::lipc::{self, Service};
use crate::weather::{Internet, Trouble};

/// Turning Wi-Fi on may take a while, and only this thread waits for it.
const PATIENCE: Duration = Duration::from_secs(20);
const CMD: &Service = &Service { name: "com.lab126.cmd", patience: PATIENCE };
const WIFID: &Service = &Service { name: "com.lab126.wifid", patience: PATIENCE };

/// Connecting usually takes a few seconds.
const CONNECT: Duration = Duration::from_secs(35);
/// Then it may be stuck, so start over once.
const STUCK: Duration = Duration::from_secs(15);
const ANSWER: Duration = Duration::from_secs(15);
/// The first try can be too early, before names can be looked up.
const TRIES: u32 = 2;

/// The programs that install system updates. The usual ways to block updates on a
/// jailbroken Kindle rename them.
const UPDATERS: [&str; 2] = ["/usr/bin/otaupd", "/usr/bin/otav3"];

/// The Kindle's Wi-Fi, with the networks that are saved on it.
pub struct Wifi;

impl Internet for Wifi {
    fn get(&self, url: &str) -> Result<String, Trouble> {
        let radio_on = is_on(CMD, "wirelessEnable");
        let wifi_on = is_on(WIFID, "enable");
        if !radio_on {
            lipc::set(CMD, "wirelessEnable", "1");
        }
        if !wifi_on {
            lipc::set(WIFID, "enable", "1");
        }
        let result = if connect() { download(url) } else { Err(Trouble::NoWifi) };
        // Back to how it was. Left on, Wi-Fi would use up the battery.
        if !wifi_on {
            lipc::set(WIFID, "enable", "0");
        }
        if !radio_on {
            lipc::set(CMD, "wirelessEnable", "0");
        }
        result
    }

    fn updates_blocked(&self) -> bool {
        !UPDATERS.iter().any(|path| Path::new(path).exists())
    }
}

fn is_on(service: &Service, property: &str) -> bool {
    lipc::get(service, property).as_deref() == Some("1")
}

fn connect() -> bool {
    let start = Instant::now();
    let mut restarted = false;
    loop {
        let state = lipc::get(WIFID, "cmState");
        let waited = start.elapsed();
        if state.as_deref() == Some("CONNECTED") {
            log::info!("wifi: connected after {:.1} s", waited.as_secs_f32());
            return true;
        }
        if waited >= CONNECT {
            log::warn!("wifi: not connected after {} s, {state:?}", waited.as_secs());
            return false;
        }
        if waited >= STUCK && !restarted {
            log::info!("wifi: starting over, {state:?}");
            restarted = true;
            lipc::set(WIFID, "enable", "0");
            sleep(Duration::from_secs(1));
            lipc::set(WIFID, "enable", "1");
        }
        sleep(Duration::from_millis(500));
    }
}

fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        // Deprecated for its lack of post-quantum algorithms. A forecast doesn't need those.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        ureq::Agent::config_builder()
            .https_only(true)
            .timeout_global(Some(ANSWER))
            .user_agent("scribble-board")
            .http_status_as_error(false)
            // Wi-Fi is off in between, so no connection lasts.
            .max_idle_connections(0)
            .build()
            .into()
    })
}

/// What goes wrong is logged without the address, as that says where the Kindle is.
fn download(url: &str) -> Result<String, Trouble> {
    let mut tries = 0;
    loop {
        tries += 1;
        let result = agent().get(url).call().and_then(|mut response| {
            let text = response.body_mut().with_config().limit(1 << 20).read_to_string()?;
            Ok((response.status().as_u16(), text))
        });
        match result {
            Ok((200, text)) => return Ok(text),
            Ok((status, _)) => {
                log::warn!("wifi: the server answered with {status}");
                return Err(Trouble::NoAnswer);
            }
            Err(error) => {
                log::warn!("wifi: no answer: {error}");
                // A wrong date on the Kindle makes every certificate look wrong.
                let insecure = match &error {
                    ureq::Error::Rustls(_) => true,
                    ureq::Error::Io(error) => error.kind() == ErrorKind::InvalidData,
                    _ => false,
                };
                if insecure {
                    return Err(Trouble::NotSecure);
                }
            }
        }
        if tries >= TRIES {
            return Err(Trouble::NoAnswer);
        }
        sleep(Duration::from_secs(2));
    }
}

