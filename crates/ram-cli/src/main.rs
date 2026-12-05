//! `ram-cli` — drive the Mastermind daemon from scripts, Task Scheduler or a
//! Stream Deck. Accounts can be named by username, alias or ID prefix.

use anyhow::{anyhow, bail, Context, Result};
use clap::{Parser, Subcommand};
use ram_core::daemon_info::DaemonInfo;
use ram_core::model::*;
use ram_core::paths::AppPaths;
use serde_json::{json, Value};

#[derive(Parser)]
#[command(name = "ram-cli", version, about = "Control the Mastermind Roblox account manager daemon")]
struct Cli {
    /// Print raw JSON instead of tables.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Fleet summary.
    Status,
    /// List accounts.
    Accounts {
        #[arg(long)]
        group: Option<String>,
    },
    /// Launch accounts into a game.
    Launch {
        /// Accounts (username, alias or ID prefix).
        accounts: Vec<String>,
        /// Launch every account in this group.
        #[arg(long)]
        group: Option<String>,
        /// Place ID, game URL, private server link or share link. Omit to open the Roblox home screen.
        #[arg(long)]
        link: Option<String>,
    },
    /// Stop running clients.
    Kill {
        accounts: Vec<String>,
        #[arg(long)]
        group: Option<String>,
        #[arg(long)]
        all: bool,
    },
    /// Send followers into the leader's current server.
    Follow {
        leader: String,
        followers: Vec<String>,
    },
    /// Check cookies and moderation status.
    Validate {
        accounts: Vec<String>,
        #[arg(long)]
        all: bool,
    },
    /// Print the current 2FA code for an account.
    Totp { account: String },
    /// Browse public servers for a place.
    Servers {
        place_id: u64,
        /// Most-populated first.
        #[arg(long)]
        desc: bool,
    },
    /// Write or remove the configured FFlags.
    Fflags {
        #[arg(value_parser = ["apply", "clear"])]
        action: String,
    },
    /// Re-arrange client windows into the grid.
    Retile,
    /// Show a group's hidden desktop (Esc or Ctrl+Shift+M returns).
    View {
        /// Group name; omit for ungrouped accounts.
        group: Option<String>,
    },
    /// Switch back from a hidden desktop to your normal one.
    Back,
    /// Clear Roblox logs and caches.
    CleanCache,
    /// Recent daemon events.
    Events,
    /// Stop the daemon (Roblox clients keep running).
    Shutdown,
}

struct Client {
    http: reqwest::Client,
    info: DaemonInfo,
}

impl Client {
    fn connect() -> Result<Self> {
        let paths = AppPaths::detect();
        let info = DaemonInfo::read(&paths).ok_or_else(|| {
            anyhow!("the Mastermind daemon isn't running (no {}). Start the app or run ram-daemon.", paths.daemon_file().display())
        })?;
        Ok(Self { http: reqwest::Client::new(), info })
    }

    async fn call(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> Result<Value> {
        let mut req = self.http.request(method, format!("{}{}", self.info.base_url(), path)).bearer_auth(&self.info.token);
        if let Some(b) = body {
            req = req.json(&b);
        }
        let resp = req.send().await.context("couldn't reach the daemon (is it running?)")?;
        let status = resp.status();
        let v: Value = resp.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            bail!("{}", v["error"].as_str().unwrap_or(status.as_str()));
        }
        Ok(v)
    }
    async fn get(&self, path: &str) -> Result<Value> {
        self.call(reqwest::Method::GET, path, None).await
    }
    async fn post(&self, path: &str, body: Value) -> Result<Value> {
        self.call(reqwest::Method::POST, path, Some(body)).await
    }
}

fn resolve(accounts: &[Account], names: &[String]) -> Result<Vec<String>> {
    names
        .iter()
        .map(|n| {
            let n_l = n.to_ascii_lowercase();
            let hits: Vec<&Account> = accounts
                .iter()
                .filter(|a| {
                    a.username.eq_ignore_ascii_case(n)
                        || a.alias.as_deref().map(|x| x.eq_ignore_ascii_case(n)).unwrap_or(false)
                        || a.id.starts_with(&n_l)
                        || a.user_id.to_string() == *n
                })
                .collect();
            match hits.as_slice() {
                [one] => Ok(one.id.clone()),
                [] => Err(anyhow!("no account matches '{n}'")),
                _ => Err(anyhow!("'{n}' matches more than one account; be more specific")),
            }
        })
        .collect()
}

#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

async fn run() -> Result<()> {
    let cli = Cli::parse();
    let c = Client::connect()?;
    let accounts = || async { Ok::<Vec<Account>, anyhow::Error>(serde_json::from_value(c.get("/v1/accounts").await?)?) };

    let out: Value = match &cli.cmd {
        Cmd::Status => {
            let v = c.get("/v1/status").await?;
            if !cli.json {
                let s: FleetSummary = serde_json::from_value(v)?;
                println!(
                    "accounts {} (valid {}, flagged {}, expired {})",
                    s.total_accounts, s.valid_accounts, s.flagged_accounts, s.expired_accounts
                );
                println!("sessions {} active, {} in game, {} rejoining, {} queued", s.active_sessions, s.in_game, s.rejoining, s.queued);
                println!("robux    {}", s.total_robux);
                println!(
                    "system   RAM {:.0}% of {} MB, CPU {:.0}%, {} Roblox processes",
                    s.stats.ram_used_pct, s.stats.ram_total_mb, s.stats.cpu_pct, s.stats.roblox_processes
                );
                if let Some(r) = s.queue_paused_reason {
                    println!("queue    PAUSED: {r}");
                }
                println!("roblox   {}", s.roblox.map(|r| r.version).unwrap_or_else(|| "not found".into()));
                return Ok(());
            }
            v
        }
        Cmd::Accounts { group } => {
            let list = accounts().await?;
            let list: Vec<Account> = list
                .into_iter()
                .filter(|a| group.as_deref().map(|g| a.group.as_deref().map(|x| x.eq_ignore_ascii_case(g)).unwrap_or(false)).unwrap_or(true))
                .collect();
            if !cli.json {
                println!("{:<10} {:<22} {:<14} {:<9} {:>8}", "ID", "NAME", "GROUP", "STATUS", "ROBUX");
                for a in &list {
                    println!(
                        "{:<10} {:<22} {:<14} {:<9} {:>8}",
                        &a.id[..8.min(a.id.len())],
                        a.label(),
                        a.group.as_deref().unwrap_or("-"),
                        format!("{:?}", a.status).to_lowercase(),
                        a.robux.map(|r| r.to_string()).unwrap_or_else(|| "-".into())
                    );
                }
                return Ok(());
            }
            serde_json::to_value(list)?
        }
        Cmd::Launch { accounts: names, group, link } => {
            let ids = resolve(&accounts().await?, names)?;
            if ids.is_empty() && group.is_none() {
                bail!("name at least one account or --group");
            }
            c.post("/v1/launch", json!({ "accountIds": ids, "group": group, "link": link })).await?
        }
        Cmd::Kill { accounts: names, group, all } => {
            let ids = resolve(&accounts().await?, names)?;
            c.post("/v1/kill", json!({ "accountIds": ids, "group": group, "all": all })).await?
        }
        Cmd::Follow { leader, followers } => {
            let list = accounts().await?;
            let leader = resolve(&list, std::slice::from_ref(leader))?.remove(0);
            let ids = resolve(&list, followers)?;
            c.post("/v1/follow", json!({ "leaderAccountId": leader, "followerAccountIds": ids })).await?
        }
        Cmd::Validate { accounts: names, all } => {
            if *all || names.is_empty() {
                c.post("/v1/accounts/validate-all", json!({})).await?
            } else {
                let mut results = Vec::new();
                for id in resolve(&accounts().await?, names)? {
                    results.push(c.post(&format!("/v1/accounts/{id}/validate"), json!({})).await?);
                }
                Value::Array(results)
            }
        }
        Cmd::Totp { account } => {
            let id = resolve(&accounts().await?, std::slice::from_ref(account))?.remove(0);
            let v = c.get(&format!("/v1/accounts/{id}/totp")).await?;
            if !cli.json {
                println!("{} ({}s left)", v["code"].as_str().unwrap_or("?"), v["remainingSecs"]);
                return Ok(());
            }
            v
        }
        Cmd::Servers { place_id, desc } => {
            let v = c.get(&format!("/v1/servers/{place_id}?order={}", if *desc { "desc" } else { "asc" })).await?;
            if !cli.json {
                let page: ServerPage = serde_json::from_value(v)?;
                println!("{:<38} {:>9} {:>6}", "JOB ID", "PLAYERS", "PING");
                for s in page.servers {
                    println!(
                        "{:<38} {:>4}/{:<4} {:>6}",
                        s.id,
                        s.playing,
                        s.max_players,
                        s.ping.map(|p| p.to_string()).unwrap_or_else(|| "-".into())
                    );
                }
                return Ok(());
            }
            v
        }
        Cmd::Fflags { action } => c.post(&format!("/v1/fflags/{action}"), json!({})).await?,
        Cmd::Retile => c.post("/v1/retile", json!({})).await?,
        Cmd::View { group } => {
            let name = ram_core::desktop::name_for_group(group.as_deref());
            c.post("/v1/desktops/view", json!({ "name": name })).await?
        }
        Cmd::Back => c.post("/v1/desktops/return", json!({})).await?,
        Cmd::CleanCache => c.post("/v1/maintenance/clean-cache", json!({})).await?,
        Cmd::Events => {
            let v = c.get("/v1/events").await?;
            if !cli.json {
                let evs: Vec<EventEntry> = serde_json::from_value(v)?;
                for e in evs {
                    println!("{} {:<7} {}", e.at.format("%H:%M:%S"), format!("{:?}", e.level).to_lowercase(), e.message);
                }
                return Ok(());
            }
            v
        }
        Cmd::Shutdown => c.post("/v1/shutdown", json!({})).await?,
    };
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(())
}
