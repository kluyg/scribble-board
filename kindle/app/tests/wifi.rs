//! Goes online with stand-ins for the Kindle's command line tools.

use std::os::unix::fs::PermissionsExt;

use scribble_board::testing::TempDir;
use scribble_board::weather::{Internet, Trouble};
use scribble_board::wifi::Wifi;

#[test]
fn leaves_wifi_as_it_was() {
    let dir = TempDir::new();
    let tool = |name: &str, script: &str| {
        let path = dir.0.join(name);
        std::fs::write(&path, format!("#!/bin/sh\ncd {}\n{script}\n", dir.0.display())).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    // Connected as soon as both are on.
    tool(
        "lipc-get-prop",
        "if [ \"$2\" = cmState ]; then\n\
         [ \"$(cat enable)$(cat wirelessEnable)\" = 11 ] && echo CONNECTED || echo NA\n\
         else cat \"$2\"; fi",
    );
    tool("lipc-set-prop", "echo \"$4\" >\"$3\"; echo \"$3 $4\" >>log");
    let path = format!("{}:{}", dir.0.display(), std::env::var("PATH").unwrap());
    // SAFETY: this is the only test in this binary; no other thread reads it.
    unsafe { std::env::set_var("PATH", path) };

    for (before, log) in [
        ("0", "wirelessEnable 1\nenable 1\nenable 0\nwirelessEnable 0\n"),
        // Someone who keeps Wi-Fi on gets to keep it on.
        ("1", ""),
    ] {
        for property in ["enable", "wirelessEnable"] {
            std::fs::write(dir.0.join(property), before).unwrap();
        }
        std::fs::write(dir.0.join("log"), "").unwrap();
        // Nobody answers there.
        assert_eq!(Wifi.get("https://127.0.0.1:1/"), Err(Trouble::NoAnswer));
        assert_eq!(std::fs::read_to_string(dir.0.join("log")).unwrap(), log);
    }
}
