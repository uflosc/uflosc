// SPDX-License-Identifier: AGPL-3.0-or-later
//! One machine that is a whole cloud: the agent on a host lets itself in at the management layer of the same computer.
//! That answers this computer without a login as long as no login is set up (`docs/server.md`) – whoever may ask it
//! is the admin already, so nothing is opened here that was closed.

use anyhow::{Context, bail};
use reqwest::Method;
use serde_json::{Value, json};

/// Asks the API of the management layer on this computer.
async fn api(url: &str, method: Method, path: &str, body: Value) -> anyhow::Result<Value> {
    let request = reqwest::Client::new().request(method, format!("{url}/api/v1{path}"));
    let request = request.header("kernoid-csrf", "1").header("content-type", "application/json");
    let answer = request.body(body.to_string()).send().await.context("no management layer answers here")?;
    let status = answer.status();
    let answer: Value = serde_json::from_slice(&answer.bytes().await?).unwrap_or(Value::Null);
    if !status.is_success() {
        bail!("the management layer refused ({}): {}", status.as_u16(), answer["error"].as_str().unwrap_or_default());
    }
    Ok(answer)
}

/// Puts this computer into the plan as a hypervisor, unless a host of its name is there, and opens an invite for it.
pub async fn invite(url: &str, name: &str) -> anyhow::Result<String> {
    let parsed = reqwest::Url::parse(url).context("the address of the management layer")?;
    if !matches!(parsed.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")) {
        bail!("{url} is not on this computer: use an invite");
    }
    let cloud = api(url, Method::GET, "/cloud", Value::Null).await?;
    let known = cloud["hosts"].as_array().and_then(|hosts| hosts.iter().find(|host| host["name"] == name));
    let host = match known {
        Some(host) => host["id"].clone(),
        None => {
            let host =
                json!({ "name": name, "system": "linux", "arch": std::env::consts::ARCH, "driver": "hypervisor" });
            api(url, Method::POST, "/hosts", host).await?["id"].take()
        }
    };
    let invite = api(url, Method::POST, "/invites", json!({ "host": host })).await?;
    Ok(invite["invite"].as_str().context("the management layer gave no invite")?.to_owned())
}

/// Says to the management layer on this computer which host it runs on.
pub async fn home(url: &str, host: &str) -> anyhow::Result<()> {
    if api(url, Method::GET, "/cloud", Value::Null).await?["home"] != host {
        api(url, Method::PUT, "/home", json!({ "host": host })).await?;
    }
    Ok(())
}
