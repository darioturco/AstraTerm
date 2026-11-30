//! One window coordinator per profile. Commands are transferred as JSON data.
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs::{File, OpenOptions},
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Launch {
    pub cwd: PathBuf,
    pub command: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct Endpoint {
    port: u16,
    token: String,
    pid: u32,
}
#[derive(Serialize, Deserialize)]
struct Message {
    token: String,
    launch: Launch,
}

pub enum Startup {
    Owner(Instance),
    Forwarded,
}
pub struct Instance {
    _lock: File,
    endpoint: PathBuf,
    stop: Arc<AtomicBool>,
    requests: mpsc::Receiver<Launch>,
    worker: Option<std::thread::JoinHandle<()>>,
}

pub fn start(profile: &Path, launch: Launch) -> Result<Startup> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(profile)?;
    }
    #[cfg(not(unix))]
    std::fs::create_dir_all(profile)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(profile.join("instance.lock"))?;
    let endpoint_path = profile.join("instance.json");
    if lock.try_lock().is_err() {
        let deadline = Instant::now() + Duration::from_secs(4);
        loop {
            if forward(&endpoint_path, &launch).is_ok() {
                return Ok(Startup::Forwarded);
            }
            if lock.try_lock().is_ok() {
                break;
            }
            if Instant::now() >= deadline {
                bail!("No se pudo contactar con la instancia abierta de AstraTerm");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret).map_err(|e| anyhow::anyhow!("Create instance token: {e}"))?;
    let token: String = secret.iter().map(|byte| format!("{byte:02x}")).collect();
    let endpoint = Endpoint {
        port: listener.local_addr()?.port(),
        token: token.clone(),
        pid: std::process::id(),
    };
    crate::config::atomic_write(&endpoint_path, &serde_json::to_vec(&endpoint)?)?;
    let (send, requests) = mpsc::sync_channel(32);
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = stop.clone();
    let worker = std::thread::spawn(move || {
        while !worker_stop.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let result = (|| -> Result<()> {
                        stream.set_read_timeout(Some(Duration::from_millis(200)))?;
                        stream.set_write_timeout(Some(Duration::from_millis(200)))?;
                        let mut bytes = Vec::new();
                        BufReader::new((&stream).take(65_537)).read_until(b'\n', &mut bytes)?;
                        ensure!(
                            bytes.len() <= 65_536 && bytes.last() == Some(&b'\n'),
                            "Invalid request size"
                        );
                        let message: Message = serde_json::from_slice(&bytes)?;
                        ensure!(message.token == token, "Invalid instance token");
                        ensure!(
                            message.launch.cwd.is_absolute() && message.launch.command.len() <= 128,
                            "Invalid launch request"
                        );
                        ensure!(
                            message
                                .launch
                                .command
                                .iter()
                                .all(|s| s.len() <= 8192 && !s.contains('\0')),
                            "Invalid command arguments"
                        );
                        send.try_send(message.launch)
                            .context("Window request queue full")?;
                        stream.write_all(b"OK")?;
                        Ok(())
                    })();
                    if result.is_err() {
                        let _ = stream.write_all(b"NO");
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                Err(_) => break,
            }
        }
    });
    Ok(Startup::Owner(Instance {
        _lock: lock,
        endpoint: endpoint_path,
        stop,
        requests,
        worker: Some(worker),
    }))
}

fn forward(path: &Path, launch: &Launch) -> Result<()> {
    let endpoint: Endpoint = serde_json::from_slice(&crate::config::read_limited(path, 1024)?)?;
    #[cfg(windows)]
    // SAFETY: gives our authenticated local coordinator permission to focus its new window.
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(endpoint.pid);
    }
    let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, endpoint.port);
    let mut stream = TcpStream::connect_timeout(&address.into(), Duration::from_millis(300))?;
    stream.set_read_timeout(Some(Duration::from_secs(1)))?;
    stream.set_write_timeout(Some(Duration::from_secs(1)))?;
    let mut bytes = serde_json::to_vec(&Message {
        token: endpoint.token,
        launch: launch.clone(),
    })?;
    bytes.push(b'\n');
    ensure!(bytes.len() <= 65_536, "Window request too large");
    stream.write_all(&bytes)?;
    let mut answer = [0; 2];
    stream.read_exact(&mut answer)?;
    ensure!(&answer == b"OK", "Window request rejected");
    Ok(())
}

impl Instance {
    pub fn requests(&self) -> impl Iterator<Item = Launch> + '_ {
        self.requests.try_iter()
    }
}
impl Drop for Instance {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        let _ = std::fs::remove_file(&self.endpoint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_launches_reach_owner_without_reinterpreting_arguments() {
        let dir = tempfile::tempdir().unwrap();
        let launch = Launch {
            cwd: dir.path().to_path_buf(),
            command: vec!["shell".into(), "literal & $() space".into()],
        };
        let Startup::Owner(owner) = start(dir.path(), launch.clone()).unwrap() else {
            panic!("owner missing")
        };
        assert!(matches!(
            start(dir.path(), launch.clone()).unwrap(),
            Startup::Forwarded
        ));
        let received = owner.requests().next().unwrap();
        assert_eq!(received.cwd, launch.cwd);
        assert_eq!(received.command, launch.command);
        let mut endpoint: Endpoint =
            serde_json::from_slice(&std::fs::read(&owner.endpoint).unwrap()).unwrap();
        endpoint.token = "wrong".into();
        let wrong = dir.path().join("wrong.json");
        std::fs::write(&wrong, serde_json::to_vec(&endpoint).unwrap()).unwrap();
        assert!(forward(&wrong, &launch).is_err());
        assert!(owner.requests().next().is_none());
        drop(owner);
        assert!(!dir.path().join("instance.json").exists());
        assert!(matches!(
            start(dir.path(), launch).unwrap(),
            Startup::Owner(_)
        ));
    }
}
