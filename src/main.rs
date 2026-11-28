//! herdr-groups: groups the Herdr sidebar agent list under one header per
//! workspace, keeping Herdr's own rows (status dot, agent name).

mod config;
mod daemon;
mod groups;
mod herdr;
mod settings;
mod ui;

const USAGE: &str = "herdr-groups: group the Herdr sidebar agent list by workspace

Usage:
  herdr-groups setup          write the managed block into Herdr's config.toml
                              (backup first, `herdr config check`, reload), then start
  herdr-groups start          start the background process (no-op if running)
  herdr-groups stop           stop it, clear its tokens and sort view, close the
                              header workspace (the config block stays)
  herdr-groups uninstall      stop, then remove the config block (backup first)
  herdr-groups status         is it running, and what would the headers be
  herdr-groups settings       settings screen (inside a Herdr pane or popup)
  herdr-groups open-settings  open the settings screen as a Herdr popup
  herdr-groups run            run in the foreground (what `start` spawns)
  herdr-groups once           one round in the foreground, then exit

`--start`, `--stop`, `--run`, `--status` and `--once` work too.

Environment:
  HERDR_SOCKET_PATH       Herdr server socket (Herdr sets it for plugin commands)
  HERDR_CONFIG_PATH       Herdr config.toml (default ~/.config/herdr/config.toml)
  HERDR_GROUPS_SETTINGS   settings file (default: Herdr's plugin config dir)
  HERDR_GROUPS_SOURCE     metadata source (default plugin:herdr-groups; set e.g.
                          dev:herdr-groups to run without installing the plugin)";

fn status() {
    match daemon::running_pid() {
        Some(pid) => println!("running pid={pid}"),
        None => println!("not running"),
    }
    println!("socket:   {}", herdr::socket_path().display());
    println!(
        "config:   {} (block {})",
        config::config_path().display(),
        if config::installed() {
            "installed"
        } else {
            "missing"
        }
    );
    println!("settings: {}", settings::path().display());
    match daemon::preview(&settings::load()) {
        Ok((_, plan, _)) => {
            for h in plan.headers {
                println!("  {h}");
            }
        }
        Err(e) => println!("herdr: {e}"),
    }
}

fn open_settings() -> Result<(), String> {
    let out = std::process::Command::new("herdr")
        .args([
            "plugin",
            "pane",
            "open",
            "--plugin",
            settings::PLUGIN_ID,
            "--entrypoint",
            "settings",
            "--placement",
            "popup",
            "--width",
            "66",
            "--height",
            "40",
            "--focus",
        ])
        .output()
        .map_err(|e| format!("cannot run herdr: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

fn print_log(r: Result<Vec<String>, String>) -> Result<(), String> {
    for line in r? {
        println!("{line}");
    }
    Ok(())
}

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_else(|| "start".into());
    let res = match arg.trim_start_matches("--") {
        "start" => daemon::start(),
        "run" => {
            daemon::run_locked();
            Ok(())
        }
        "once" => {
            daemon::run(true);
            Ok(())
        }
        "stop" => {
            daemon::stop();
            Ok(())
        }
        "status" => {
            status();
            Ok(())
        }
        "setup" => {
            let mut cfg = settings::load();
            if !cfg.enabled {
                cfg.enabled = true;
                let _ = settings::save(&cfg);
            }
            print_log(config::apply(&cfg, true)).and_then(|_| daemon::start())
        }
        "uninstall" => {
            daemon::stop();
            print_log(config::remove()).map(|_| {
                println!(
                    "herdr-groups removed from the config; to delete the plugin itself: \
                          herdr plugin uninstall herdr-groups"
                );
            })
        }
        "settings" => ui::run(),
        "open-settings" => open_settings(),
        "help" | "h" | "-h" => {
            println!("{USAGE}");
            Ok(())
        }
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    };
    if let Err(e) = res {
        eprintln!("herdr-groups: {e}");
        std::process::exit(1);
    }
}
