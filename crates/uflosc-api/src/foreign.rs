// SPDX-License-Identifier: AGPL-3.0-or-later
//! Asks the name servers of our zones that are no hosts of the cloud whether they answer with our signatures
//! (`uflosc_service::Asked`): over TCP, at every address of theirs. Nobody is asked who was not written down.

use std::{io, net::SocketAddr, time::Duration};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpStream, lookup_host},
    time::timeout,
};
use uflosc_service::{ASKED, Asked, now_ms};

use crate::Server;

const LOOK_EVERY: Duration = Duration::from_secs(5);
const PATIENCE: Duration = Duration::from_secs(5);

/// How many addresses of one server are asked at most.
const ADDRESSES: usize = 4;

/// Asks whom it is time to ask, for as long as the server runs.
pub(crate) async fn keep(server: Server) {
    loop {
        let due = server.workspace().foreign_due();
        for asked in due {
            look(&server, &asked).await;
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
}

/// Asks one, and keeps what it says.
pub(crate) async fn look(server: &Server, asked: &Asked) {
    let problem = ask(asked).await;
    server.workspace().foreign_said(asked, problem);
}

async fn ask(asked: &Asked) -> Option<String> {
    let found = timeout(PATIENCE, lookup_host((asked.server.as_str(), 53))).await;
    let Ok(Ok(found)) = found else { return Some("its address is not found".into()) };
    let (mut reached, mut problem) = (false, None);
    for address in found.take(ADDRESSES) {
        match timeout(PATIENCE, at(asked, address)).await {
            Ok(Ok(Ok(()))) => reached = true,
            Ok(Ok(Err(why))) => return Some(why.into()),
            // This computer may have no IPv6: then the other addresses say enough.
            Ok(Err(_)) | Err(_) => problem = Some("it cannot be reached".to_owned()),
        }
    }
    problem.filter(|_| !reached).or_else(|| (!reached).then(|| "its address is not found".into()))
}

async fn at(asked: &Asked, address: SocketAddr) -> io::Result<Result<(), &'static str>> {
    let mut stream = TcpStream::connect(address).await?;
    for kind in ASKED {
        let (id, question) = asked.question(kind).ok_or(io::ErrorKind::InvalidInput)?;
        let length = u16::try_from(question.len()).map_err(io::Error::other)?;
        stream.write_all(&[&length.to_be_bytes()[..], &question].concat()).await?;
        let mut answer = vec![0; stream.read_u16().await?.into()];
        stream.read_exact(&mut answer).await?;
        if let Err(why) = asked.judge(kind, id, &answer, now_ms() / 1000) {
            return Ok(Err(why));
        }
    }
    Ok(Ok(()))
}
