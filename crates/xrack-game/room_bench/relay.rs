use std::{io, time::Duration};
// Delay complete stream blocks rather than dropping bytes from a TCP
// stream, which would corrupt the protocol. Each direction has its own task.
pub(super) async fn forward(
    mut reader: tokio::net::tcp::OwnedReadHalf,
    mut writer: tokio::net::tcp::OwnedWriteHalf,
    mut seed: u64,
    lag: u32,
    jitter: u32,
) -> io::Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    // Schedule a bounded number of in-flight blocks. A sleep after each
    // read would incorrectly charge a full link delay for every TCP block,
    // turning latency into an artificial bandwidth cap.
    use tokio::time::{Instant as Deadline, sleep_until, timeout_at};
    let mut buf = vec![0; 65536];
    let mut queue = std::collections::VecDeque::<(Deadline, Vec<u8>)>::new();
    let mut bytes = 0;
    let mut eof = false;
    loop {
        if let Some((at, _)) = queue.front() {
            if bytes >= 1024 * 1024 || queue.len() >= 128 || eof || *at <= Deadline::now() {
                sleep_until(*at).await;
                if let Some((_, data)) = queue.pop_front() {
                    bytes -= data.len();
                    writer.write_all(&data).await?;
                }
                continue;
            }
        } else if eof {
            return writer.shutdown().await;
        }
        let len = if let Some((at, _)) = queue.front() {
            match timeout_at(*at, reader.read(&mut buf)).await {
                Ok(read) => read?,
                Err(_) => continue,
            }
        } else {
            reader.read(&mut buf).await?
        };
        if len == 0 {
            eof = true;
            continue;
        }
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let wait = u64::from(lag) + (seed >> 32) % (u64::from(jitter) + 1);
        let due = Deadline::now() + Duration::from_millis(wait);
        // FIFO applies head-of-line blocking if the next delay is shorter.
        queue.push_back((due, buf[..len].to_vec()));
        bytes += len;
    }
}

pub(super) async fn relay_room(
    listener: tokio::net::TcpListener,
    target: std::net::SocketAddr,
    lag: u32,
    jitter: u32,
    mut seed: u64,
) -> io::Result<()> {
    let mut streams = tokio::task::JoinSet::new();
    loop {
        let (socket, _) = listener.accept().await?;
        while let Some(done) = streams.try_join_next() {
            if let Err(e) = done.map_err(io::Error::other)?
                && !matches!(
                    io::Error::kind(&e),
                    io::ErrorKind::ConnectionReset | io::ErrorKind::BrokenPipe
                )
            {
                return Err(e);
            }
        }
        if streams.len() >= 512 {
            return Err(io::Error::other("Too many active room relays"));
        }
        seed = seed.wrapping_add(2);
        streams.spawn(async move {
            let upstream = tokio::time::timeout(
                Duration::from_secs(4),
                tokio::net::TcpStream::connect(target),
            )
            .await??;
            upstream.set_nodelay(true)?;
            socket.set_nodelay(true)?;
            let (a, b) = socket.into_split();
            let (c, d) = upstream.into_split();
            let mut pair = tokio::task::JoinSet::new();
            pair.spawn(forward(a, d, seed * 2, lag, jitter));
            pair.spawn(forward(c, b, seed * 2 + 1, lag, jitter));
            pair.join_next()
                .await
                .ok_or_else(|| io::Error::other("Missing relay stream"))?
                .map_err(io::Error::other)?
        });
    }
}
