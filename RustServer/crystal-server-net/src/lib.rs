use std::{
    collections::HashMap,
    io,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use crystal_shared_proto::packet::{PacketBuffer, RawPacket};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

struct IpState {
    blocked_until: Option<Instant>,
    active: u16,
}

struct IpLimiter {
    max_ip: u16,
    block_duration: Duration,
    states: Mutex<HashMap<IpAddr, IpState>>,
}

impl IpLimiter {
    fn new(max_ip: u16, block_duration: Duration) -> Self {
        IpLimiter {
            max_ip,
            block_duration,
            states: Mutex::new(HashMap::new()),
        }
    }

    /// Attempt to acquire a connection slot for the given IP address.
    /// Returns true if the connection is allowed, or false if the IP is
    /// currently blocked or has reached the maximum concurrent connection
    /// count.
    fn try_acquire(&self, ip: IpAddr) -> bool {
        let now = Instant::now();
        let mut map = self.states.lock().unwrap();
        let entry = map.entry(ip).or_insert(IpState {
            blocked_until: None,
            active: 0,
        });

        if let Some(until) = entry.blocked_until {
            if until > now {
                return false;
            }
        }

        if self.max_ip > 0 && entry.active >= self.max_ip {
            entry.blocked_until = Some(now + self.block_duration);
            return false;
        }

        entry.active = entry.active.saturating_add(1);
        true
    }

    fn release(&self, ip: IpAddr) {
        let mut map = match self.states.lock() {
            Ok(m) => m,
            Err(_) => return,
        };
        if let Some(entry) = map.get_mut(&ip) {
            if entry.active > 0 {
                entry.active -= 1;
            }
        }
    }
}

struct IpGuard {
    limiter: Arc<IpLimiter>,
    ip: IpAddr,
}

impl Drop for IpGuard {
    fn drop(&mut self) {
        self.limiter.release(self.ip);
    }
}

pub trait ConnectionHandler: Send + 'static {
    /// Called right after a TCP connection is accepted, before any packets are read.
    /// Can return zero or more raw responses to send immediately (e.g. handshake).
    fn on_connect(&mut self) -> Vec<Vec<u8>> {
        Vec::new()
    }

    /// Consume an incoming packet and return zero or more raw responses
    /// that should be written back to the client immediately.
    fn handle_packet(&mut self, packet: RawPacket) -> Vec<Vec<u8>>;

    /// Called regularly by the transport layer even when no packets are read,
    /// so the handler can emit unsolicited responses (e.g. broadcasts or
    /// world events) to the client.
    fn poll_outbound(&mut self) -> Vec<Vec<u8>> {
        Vec::new()
    }

    fn should_close(&self) -> bool {
        false
    }

    /// Called once when the TCP connection is closed (EOF or error) so the
    /// handler can perform any necessary cleanup or persistence. Any
    /// responses returned here are ignored by the transport layer.
    fn on_disconnect(&mut self) {}
}

pub type HandlerFactory = Arc<dyn Fn() -> Box<dyn ConnectionHandler> + Send + Sync + 'static>;

pub async fn run_server(
    addr: SocketAddr,
    factory: HandlerFactory,
    max_ip: u16,
    ip_block_seconds: u64,
) -> io::Result<()> {
    let listener = TcpListener::bind(addr).await?;
    let block_secs = if ip_block_seconds == 0 {
        1
    } else {
        ip_block_seconds
    };
    let limiter = Arc::new(IpLimiter::new(max_ip, Duration::from_secs(block_secs)));

    loop {
        let (stream, peer_addr) = match listener.accept().await {
            Ok(v) => v,
            Err(e) => {
                // On Windows, an inbound connection that is aborted/reset
                // during the accept handshake can surface as an accept error
                // (e.g. WSAECONNRESET / os error 10054). Treat this as
                // transient so the server keeps running.
                eprintln!("[net] accept error: {}", e);
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };
        let factory = factory.clone();
        let limiter = limiter.clone();

        tokio::spawn(async move {
            let ip = peer_addr.ip();
            if !limiter.try_acquire(ip) {
                eprintln!(
                    "[net] rejecting connection from {} due to IP limits or temporary block",
                    ip
                );
                return;
            }

            let _ = handle_connection(stream, factory, limiter, ip).await;
        });
    }
}

async fn handle_connection(
    mut stream: TcpStream,
    factory: HandlerFactory,
    limiter: Arc<IpLimiter>,
    ip: IpAddr,
) -> io::Result<()> {
    let _guard = IpGuard { limiter, ip };
    stream.set_nodelay(true)?;

    let mut handler = factory();
    let result = serve(&mut stream, handler.as_mut()).await;
    handler.on_disconnect();
    result
}

/// 每轮读包后合并写出，保留列表中的原始包顺序。所有错误统一回到上层保存角色。
async fn serve(stream: &mut TcpStream, handler: &mut dyn ConnectionHandler) -> io::Result<()> {
    let (mut reader, writer) = stream.split();
    let mut writer = tokio::io::BufWriter::with_capacity(16384, writer);
    for packet in handler.on_connect() {
        writer.write_all(&packet).await?;
    }
    writer.flush().await?;
    let mut buf = PacketBuffer::default();
    let mut block = [0u8; 4096];
    while !handler.should_close() {
        if let Ok(result) =
            tokio::time::timeout(Duration::from_millis(50), reader.read(&mut block)).await
        {
            let n = result?;
            if n == 0 {
                break;
            }
            buf.push(&block[..n]);
            while let Some(packet) = buf.next_packet()? {
                for response in handler.handle_packet(packet) {
                    writer.write_all(&response).await?;
                }
                if handler.should_close() {
                    break;
                }
            }
        }
        if !handler.should_close() {
            for response in handler.poll_outbound() {
                writer.write_all(&response).await?;
            }
        }
        writer.flush().await?;
    }
    Ok(())
}
