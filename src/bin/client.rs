#![windows_subsystem = "windows"]
use anyhow::{ensure, Context, Result};
use std::{
    net::{Ipv4Addr, SocketAddr, TcpStream, UdpSocket},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use windows_remote_mcp::*;

#[path = "../desktop.rs"]
mod desktop;

fn discover() -> Result<Vec<Ipv4Addr>> {
    let adapters = interfaces()?;
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket.set_broadcast(true)?;
    socket.set_read_timeout(Some(Duration::from_millis(250)))?;
    for i in &adapters {
        if !i.ip.is_loopback() {
            if let Some(dest) = i.broadcast {
                let _ = socket.send_to(PROBE, (dest, PORT));
            }
        }
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut candidates = Vec::new();
    let mut buf = [0; 128];
    while Instant::now() < deadline && candidates.len() < 16 {
        if let Ok((n, SocketAddr::V4(peer))) = socket.recv_from(&mut buf) {
            if peer.port() == PORT
                && &buf[..n] == OFFER
                && adapters.iter().any(|i| local(i, *peer.ip()))
                && !candidates.contains(peer.ip())
            {
                candidates.push(*peer.ip());
            }
        }
    }
    Ok(candidates)
}

fn connect(ip: Ipv4Addr, key: &Key) -> Result<Channel> {
    ensure!(
        interfaces()?.iter().any(|i| local(i, ip)),
        "Use a private IPv4 address on a directly connected subnet"
    );
    let tcp = TcpStream::connect_timeout(&(ip, PORT).into(), Duration::from_secs(3))?;
    Channel::connect(tcp, key, true)
}

use gui::{Window, STOP, TICK};
const KEY: usize = 10;
const HOST: usize = 11;
const CONNECT: usize = 12;
const CONTROL: usize = 13;
const STATUS: usize = 14;

fn find(path: String, host: String) -> Result<(Ipv4Addr, Channel)> {
    let key =
        read_key(path.trim().trim_matches('"').as_ref()).context("Check the pairing key file")?;
    if !host.trim().is_empty() {
        let ip = host.trim().parse().context("Enter a valid IPv4 address")?;
        return Ok((ip, connect(ip, &key)?));
    }
    for ip in discover()? {
        if let Ok(channel) = connect(ip, &key) {
            return Ok((ip, channel));
        }
    }
    anyhow::bail!("No paired server found. Enter Device 1's IPv4 address and connect again.")
}

enum Update {
    Paired(Ipv4Addr, Box<Channel>),
    Activity(String),
    Ended(String),
}
fn share(mut channel: Channel, tx: &mpsc::Sender<Update>) -> Result<()> {
    channel.send(&std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows".into()))?;
    loop {
        let Some(action) = channel.read::<Option<Action>>(1024)? else {
            channel.send(&Reply::Text("pong".into()))?;
            continue;
        };
        tx.send(Update::Activity(format!("{action:?}")))?;
        let reply = desktop::execute(action).unwrap_or_else(|e| Reply::Error(e.to_string()));
        channel.send(&reply)?;
    }
}

fn run() -> Result<()> {
    desktop::init();
    let mut args = std::env::args().skip(1);
    let path = match args.next() {
        Some(path) => path,
        None => std::env::current_exe()?
            .with_file_name("pair.key")
            .display()
            .to_string(),
    };
    let ui = Window::new("Windows Remote MCP - Client", "Share this PC")?;
    ui.label(2, "Pairing key file", 56, 21);
    ui.field(KEY, &path, 78);
    ui.label(
        3,
        "Server IPv4   /   Leave blank for automatic discovery",
        113,
        22,
    );
    ui.field(HOST, &args.next().unwrap_or_default(), 136);
    ui.button(CONNECT, "Connect", 24, 176, 205);
    ui.button(CONTROL, "Allow sharing", 246, 176, 230);
    ui.enable(CONTROL, false);
    ui.label(
        STATUS,
        "Disconnected. Connect to verify the server before sharing.",
        224,
        70,
    );
    let mut updates = None::<mpsc::Receiver<Update>>;
    let mut pending = None;
    let mut active = None::<TcpStream>;
    let mut peer = Ipv4Addr::UNSPECIFIED;
    ui.run(true,move|ui,event|{
        let mut end=None;
        match event{
            CONNECT if updates.is_none()=>{
                let (path,host)=(ui.text(KEY),ui.text(HOST));
                for id in [KEY,HOST,CONNECT]{ui.enable(id,false)}
                ui.set(STATUS,"Looking for a paired server...");
                let (tx,rx)=mpsc::channel();
                updates=Some(rx);
                thread::spawn(move||{
                    let result=match find(path,host){
                        Ok((ip,ch))=>Update::Paired(ip,Box::new(ch)),
                        Err(e)=>Update::Ended(format!("{e:#}"))
                    };
                    let _=tx.send(result);
                });
            }
            CONTROL if pending.is_some()=>{
                let (ch,deadline):(Box<Channel>,Instant)=pending.take().unwrap();
                if Instant::now()>=deadline{end=Some("Approval expired. Connect again.".into())}
                else if let Ok(socket)=ch.stop_handle(){
                    active=Some(socket);
                    ui.tray(true);
                    ui.set(CONTROL,"Stop sharing");
                    ui.set(STATUS,&format!("Sharing with {peer}. Closing this window keeps sharing active."));
                    let (tx,rx)=mpsc::channel();
                    updates=Some(rx);
                    thread::spawn(move||{
                        if let Err(e)=share(*ch,&tx){let _=tx.send(Update::Ended(format!("Disconnected: {e}")));}
                    });
                }else{end=Some("Connection closed.".into())}
            }
            STOP|CONTROL if active.is_some()=>end=Some("Sharing stopped.".into()),
            TICK=>{
                if pending.as_ref().is_some_and(|(_,deadline)|Instant::now()>=*deadline){
                    end=Some("Approval expired. Connect again.".into());
                }else if let Some(rx)=&updates{
                    match rx.try_recv(){
                        Ok(Update::Paired(ip,ch))=>{
                            peer=ip;
                            pending=Some((ch,Instant::now()+Duration::from_secs(20)));
                            ui.set(STATUS,&format!("Paired with {ip}. Allow screen capture and mouse control? Approval expires in 20 seconds."));
                            ui.enable(CONTROL,true);
                            ui.show();
                        }
                        Ok(Update::Activity(action))=>ui.set(STATUS,&format!("Sharing with {peer}\r\nLast request: {action}")),
                        Ok(Update::Ended(reason))=>end=Some(reason),
                        Err(mpsc::TryRecvError::Disconnected) if pending.is_none()=>end=Some("Disconnected.".into()),
                        _=>()
                    }
                }
            }
            _=>()
        }
        if let Some(reason)=end{
            if let Some(socket)=active.take(){let _=socket.shutdown(std::net::Shutdown::Both);}
            pending=None;
            updates=None;
            ui.tray(false);
            ui.set(STATUS,&reason);
            ui.enable(CONTROL,false);
            ui.set(CONTROL,"Allow sharing");
            for id in [KEY,HOST,CONNECT]{ui.enable(id,true)}
        }
    });
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        gui::error(&e.to_string())
    }
}
