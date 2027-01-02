//! Gets something from the internet, with Wi-Fi on only for that long.

use std::io::ErrorKind;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::lipc::{self, Service};
use crate::sync::{Relay, Sender};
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
/// Drawings take longer.
const SEND: Duration = Duration::from_secs(30);
/// The first try can be too early, before names can be looked up.
const TRIES: u32 = 2;

/// The programs that install system updates. The usual ways to block updates on a
/// jailbroken Kindle rename them.
const UPDATERS: [&str; 2] = ["/usr/bin/otaupd", "/usr/bin/otav3"];

/// The Kindle's Wi-Fi, with the networks that are saved on it.
pub struct Wifi;

/// The weather and the phones may want it at the same time. The first one turns it on, and
/// the last one puts it back to how it was.
struct Users {
    count: u32,
    radio_was_on: bool,
    wifi_was_on: bool,
}

static USERS: Mutex<Users> = Mutex::new(Users { count: 0, radio_was_on: false, wifi_was_on: false });
/// Connecting may turn Wi-Fi off and on again, so only one at a time.
static CONNECTING: Mutex<()> = Mutex::new(());

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn online<T>(work: impl FnOnce() -> Result<T, Trouble>) -> Result<T, Trouble> {
    {
        let mut users = lock(&USERS);
        if users.count == 0 {
            users.radio_was_on = is_on(CMD, "wirelessEnable");
            users.wifi_was_on = is_on(WIFID, "enable");
            if !users.radio_was_on {
                lipc::set(CMD, "wirelessEnable", "1");
            }
            if !users.wifi_was_on {
                lipc::set(WIFID, "enable", "1");
            }
        }
        users.count += 1;
    }
    let connected = {
        let _only_one = lock(&CONNECTING);
        connect()
    };
    let result = if connected { work() } else { Err(Trouble::NoWifi) };
    let mut users = lock(&USERS);
    users.count -= 1;
    if users.count == 0 {
        // Left on, Wi-Fi would use up the battery.
        if !users.wifi_was_on {
            lipc::set(WIFID, "enable", "0");
        }
        if !users.radio_was_on {
            lipc::set(CMD, "wirelessEnable", "0");
        }
    }
    result
}

impl Relay for Wifi {
    fn online(&self, work: &mut dyn FnMut(&Sender) -> Result<(), Trouble>) -> Result<(), Trouble> {
        online(|| {
            // One connection for everything, as starting one is slow.
            let agent = new_agent(SEND, 1);
            work(&|method, url, token, body| {
                ask(|| {
                    let request = ureq::http::Request::builder()
                        .method(method)
                        .uri(url)
                        .header("authorization", format!("Bearer {token}"))
                        .header("content-type", "application/json")
                        .body(body)
                        .map_err(ureq::Error::from)?;
                    agent.run(request)
                })
            })
        })
    }

    fn updates_blocked(&self) -> bool {
        updates_blocked()
    }
}

impl Internet for Wifi {
    fn get(&self, url: &str) -> Result<String, Trouble> {
        online(|| match ask(|| agent().get(url).call())? {
            (200, text) => Ok(text),
            (status, _) => {
                log::warn!("wifi: the server answered with {status}");
                Err(Trouble::NoAnswer)
            }
        })
    }

    fn updates_blocked(&self) -> bool {
        updates_blocked()
    }
}

fn updates_blocked() -> bool {
    !UPDATERS.iter().any(|path| Path::new(path).exists())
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
    // Wi-Fi is off in between, so no connection lasts.
    AGENT.get_or_init(|| new_agent(ANSWER, 0))
}

fn new_agent(patience: Duration, connections: usize) -> ureq::Agent {
    // Deprecated for its lack of post-quantum algorithms. A forecast doesn't need those, and
    // notes are encrypted once more.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(patience))
        .user_agent("scribble-board")
        .http_status_as_error(false)
        .max_idle_connections(connections)
        .build()
        .into()
}

/// The status and the text of the answer. What goes wrong is logged without the address, as
/// that says where the Kindle is.
fn ask(
    send: impl Fn() -> Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<(u16, String), Trouble> {
    let mut tries = 0;
    loop {
        tries += 1;
        let result = send().and_then(|mut response| {
            let text = response.body_mut().with_config().limit(8 << 20).read_to_string()?;
            Ok((response.status().as_u16(), text))
        });
        match result {
            Ok(answer) => return Ok(answer),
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

