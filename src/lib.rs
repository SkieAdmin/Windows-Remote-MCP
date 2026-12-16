use anyhow::{bail, ensure, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::{
    net::{Ipv4Addr, TcpStream},
    path::Path,
    time::Duration,
};
use tungstenite::{Message, WebSocket};

pub const PORT: u16 = 29;
pub const PROBE: &[u8] = b"windows-remote-mcp/1/discover";
pub const OFFER: &[u8] = b"windows-remote-mcp/1/here";
pub type Key = [u8; 32];

pub fn read_key(path: &Path) -> Result<Key> {
    STANDARD
        .decode(std::fs::read_to_string(path)?.trim())?
        .try_into()
        .map_err(|_| anyhow::anyhow!("Expected a 32-byte base64 key"))
}

pub fn interfaces() -> Result<Vec<if_addrs::Ifv4Addr>> {
    Ok(if_addrs::get_if_addrs()?
        .into_iter()
        .filter_map(|i| match i.addr {
            if_addrs::IfAddr::V4(v) if v.ip.is_private() || v.ip.is_loopback() => Some(v),
            _ => None,
        })
        .collect())
}

pub fn local(a: &if_addrs::Ifv4Addr, b: Ipv4Addr) -> bool {
    if a.ip.is_loopback() {
        return b.is_loopback();
    }
    b.is_private()
        && u32::from(a.netmask) != 0
        && (u32::from(a.ip) ^ u32::from(b)) & u32::from(a.netmask) == 0
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(
    tag = "name",
    content = "arguments",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Action {
    Status {},
    MoveMouse { x: i32, y: i32 },
    Click { x: i32, y: i32 },
    Screenshot {},
}
#[derive(Serialize, Deserialize, Debug)]
pub enum Reply {
    Text(String),
    Image(String),
    Error(String),
}

pub struct Channel {
    ws: WebSocket<TcpStream>,
    cipher: snow::TransportState,
}

fn receive(ws: &mut WebSocket<TcpStream>) -> Result<tungstenite::Bytes> {
    match ws.read()? {
        Message::Binary(b) => Ok(b),
        _ => bail!("Expected a binary frame"),
    }
}

impl Channel {
    pub fn stop_handle(&self) -> Result<TcpStream> {
        Ok(self.ws.get_ref().try_clone()?)
    }
    pub fn connect(stream: TcpStream, key: &Key, initiator: bool) -> Result<Self> {
        stream.set_read_timeout(Some(Duration::from_secs(6)))?;
        stream.set_write_timeout(Some(Duration::from_secs(10)))?;
        stream.set_nodelay(true)?;
        let mut config = tungstenite::protocol::WebSocketConfig::default();
        config.max_message_size = Some(65535);
        config.max_frame_size = Some(65535);
        let builder =
            snow::Builder::new("Noise_NNpsk0_25519_ChaChaPoly_BLAKE2s".parse()?).psk(0, key);
        let (mut ws, mut hs) = if initiator {
            let url = format!("ws://{}/", stream.peer_addr()?);
            (
                tungstenite::client::client_with_config(url, stream, Some(config))
                    .map_err(|e| anyhow::anyhow!("{e}"))?
                    .0,
                builder.build_initiator()?,
            )
        } else {
            (
                tungstenite::accept_with_config(stream, Some(config))
                    .map_err(|e| anyhow::anyhow!("{e}"))?,
                builder.build_responder()?,
            )
        };
        let mut buf = [0; 1024];
        for sending in [initiator, !initiator] {
            if sending {
                let n = hs.write_message(&[], &mut buf)?;
                ws.send(Message::binary(buf[..n].to_vec()))?;
            } else {
                hs.read_message(&receive(&mut ws)?, &mut buf)?;
            }
        }
        ws.get_mut()
            .set_read_timeout(Some(Duration::from_secs(25)))?;
        Ok(Self {
            ws,
            cipher: hs.into_transport_mode()?,
        })
    }

    // Each encrypted record starts with a final-chunk flag.
    pub fn send(&mut self, msg: &impl Serialize) -> Result<()> {
        let bytes = serde_json::to_vec(msg)?;
        let mut chunks = bytes.chunks(60000).peekable();
        let mut buf = vec![0; 65535];
        while let Some(chunk) = chunks.next() {
            let mut data = vec![chunks.peek().is_none() as u8];
            data.extend_from_slice(chunk);
            let n = self.cipher.write_message(&data, &mut buf)?;
            self.ws.send(Message::binary(buf[..n].to_vec()))?;
        }
        Ok(())
    }
    pub fn read<T: serde::de::DeserializeOwned>(&mut self, limit: usize) -> Result<T> {
        let mut out = Vec::new();
        let mut buf = vec![0; 65535];
        loop {
            let data = receive(&mut self.ws)?;
            ensure!(data.len() >= 18, "Short record");
            let n = self.cipher.read_message(&data, &mut buf)?;
            ensure!(
                n > 1 && buf[0] <= 1 && out.len() + n - 1 <= limit,
                "Invalid record"
            );
            out.extend_from_slice(&buf[1..n]);
            if buf[0] == 1 {
                return Ok(serde_json::from_slice(&out)?);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subnet() {
        let a = if_addrs::Ifv4Addr {
            ip: Ipv4Addr::new(192, 168, 1, 3),
            netmask: Ipv4Addr::new(255, 255, 255, 0),
            prefixlen: 24,
            broadcast: None,
        };
        assert!(local(&a, Ipv4Addr::new(192, 168, 1, 42)));
        assert!(!local(&a, Ipv4Addr::new(192, 168, 2, 42)));
        assert!(!local(&a, Ipv4Addr::new(8, 8, 8, 8)));
    }
    #[test]
    fn transport() {
        for matching in [true, false] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let worker = std::thread::spawn(move || {
                let connection = Channel::connect(listener.accept().unwrap().0, &[1; 32], false);
                if matching {
                    let mut ch = connection.unwrap();
                    assert_eq!(ch.read::<String>(200000).unwrap(), "a".repeat(180000));
                    ch.send(&42).unwrap();
                } else {
                    assert!(connection.is_err())
                }
            });
            let connection = Channel::connect(
                TcpStream::connect(addr).unwrap(),
                &[if matching { 1 } else { 2 }; 32],
                true,
            );
            if matching {
                let mut ch = connection.unwrap();
                ch.send(&"a".repeat(180000)).unwrap();
                assert_eq!(ch.read::<i32>(50).unwrap(), 42);
            } else {
                assert!(connection.is_err())
            }
            worker.join().unwrap();
        }
    }
}
pub mod gui;
