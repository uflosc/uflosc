// SPDX-License-Identifier: AGPL-3.0-or-later
//! The commands about the cloud at a running management layer: `uflosc` itself on both sides.

use std::{
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

const TEXT: &str = r#"
uflosc = 1

[network.inside]
cidr = "10.10.0.0/24"
closed = true
outside = "nothing"

[vm.web]
system = "nixos"
arch = "x86_64"
cpus = 2
memory = "2 GiB"
disk = "20 GiB"
networks = [{ name = "inside", ip = "10.10.0.2" }]

[vm.db]
system = "nixos"
arch = "x86_64"
cpus = 1
memory = "1 GiB"
disk = "20 GiB"
networks = [{ name = "inside", ip = "10.10.0.3" }]

[[rule]]
from = "vm.web"
to = "vm.db"
allow = ["tcp/5432"]
note = "the shop"
"#;

struct Layer {
    child: Child,
    folder: PathBuf,
    server: String,
}

impl Drop for Layer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Layer {
    fn start() -> Self {
        let folder = std::env::temp_dir().join(format!("uflosc-commands-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        // Free a moment ago: nobody else takes it that fast.
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut command = Command::new(env!("CARGO_BIN_EXE_uflosc"));
        command.args(["serve", "--port", &port.to_string(), "--data"]).arg(folder.join("cloud"));
        let child = command.stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        let layer = Layer { child, folder, server: format!("http://127.0.0.1:{port}") };
        let until = Instant::now() + Duration::from_secs(20);
        while !layer.run(&["list", "machines"]).1.contains("NAME") {
            assert!(Instant::now() < until, "it does not start");
            std::thread::sleep(Duration::from_millis(50));
        }
        layer
    }

    /// The code it ends with, and what it says.
    fn run(&self, arguments: &[&str]) -> (i32, String) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_uflosc"));
        command.args(arguments).env_clear().env("XDG_STATE_HOME", &self.folder).env("UFLOSC_SERVER", &self.server);
        let output = command.stdin(Stdio::null()).output().unwrap();
        let text = String::from_utf8_lossy(&output.stdout).into_owned() + &String::from_utf8_lossy(&output.stderr);
        (output.status.code().unwrap(), text)
    }

    /// What it says when it goes well.
    fn says(&self, arguments: &[&str]) -> String {
        let (code, text) = self.run(arguments);
        assert_eq!(code, 0, "{arguments:?}: {text}");
        text
    }
}

#[test]
fn the_cloud_at_a_command_line() {
    let layer = Layer::start();
    assert_eq!(layer.run(&["since"]), (1, "Error: no text was applied yet\n".into()));
    let text = layer.folder.join("cloud.toml");
    std::fs::write(&text, TEXT).unwrap();
    let text = text.to_str().unwrap();
    let preview = layer.run(&["preview", text]).1;
    let code = preview.lines().rev().find_map(|line| line.strip_prefix("Preview ")).unwrap();
    layer.says(&["apply", text, "--preview", code]);

    let machines = layer.says(&["list", "machines"]);
    let lines: Vec<&str> = machines.lines().collect();
    assert_eq!(lines.len(), 3, "{machines}");
    assert!(lines.contains(&"web   planned  –     2 CPU, 2048 MiB  10.10.0.2"), "{machines}");
    assert!(layer.says(&["list", "networks"]).contains("inside  10.10.0.0/24  closed  nothing"));
    assert!(layer.says(&["list", "rules"]).contains("vm.web  vm.db  tcp/5432   the shop"));
    assert_eq!(layer.says(&["list", "domains"]).lines().count(), 1);
    assert_eq!(layer.run(&["list", "secrets"]).0, 1);
    let web = layer.says(&["show", "web"]);
    assert!(web.starts_with("vm.web\n") && web.contains("  networks   inside 10.10.0.2"), "{web}");
    assert!(layer.says(&["show", "inside"]).contains("  machines   "));
    assert_eq!(layer.run(&["show", "nobody"]).0, 1);

    let (may, why) = layer.run(&["reach", "web", "db", "tcp/5432"]);
    assert_eq!((may, why.trim()), (0, "yes: web → db, tcp/5432 – the rule vm.web → vm.db allows it"));
    let (may, why) = layer.run(&["reach", "db", "web", "ping"]);
    assert_eq!((may, why.trim()), (2, "no: db → web, ping – no rule allows it"));
    let (may, why) = layer.run(&["reach", "db", "192.0.2.1", "tcp/443"]);
    assert_eq!((may, why.trim()), (2, "no: db → 192.0.2.1, tcp/443 – inside does not let it go there"));
    assert_eq!(layer.run(&["reach", "db", "web", "nonsense"]).0, 1);

    assert!(layer.says(&["since"]).starts_with("Nothing was changed since"));
    // On no host yet: the plan says why not.
    assert_eq!(layer.run(&["start", "web"]).0, 1);
    // Nobody can be asked here; and one that a rule names stays.
    assert!(layer.run(&["remove", "web"]).1.contains("--yes"));
    assert_eq!(layer.run(&["remove", "web", "--yes"]).0, 1);
    std::fs::write(text, TEXT.split("[[rule]]").next().unwrap()).unwrap();
    let preview = layer.run(&["preview", text]).1;
    let code = preview.lines().rev().find_map(|line| line.strip_prefix("Preview ")).unwrap();
    layer.says(&["apply", text, "--preview", code]);
    assert_eq!(layer.says(&["remove", "web", "--yes"]), "web is out of the plan.\n");
    let since = layer.says(&["since"]);
    assert!(since.contains("1 change\n") && since.contains("- vm.web"), "{since}");
    let history = layer.says(&["history", "--limit", "1"]);
    assert!(history.lines().count() == 2 && history.ends_with("local  vm removed  web\n"), "{history}");
}
