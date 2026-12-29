//! Optional bounded stream for endurance tests. The callback and renderer
//! only enqueue scalar values. A full queue is reported, never backpressured.
use super::{WindowFrame, phases::Intervals};
use std::{
    fs::File,
    io::{self, BufWriter, Write},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

enum Message {
    Render(Box<([u64; 27], Intervals)>),
    #[cfg(target_os = "macos")]
    Presentation(u64, u64),
    Finish,
}
#[derive(Clone)]
struct Sender {
    queue: mpsc::SyncSender<Message>,
    lost: Arc<AtomicU64>,
}
impl Sender {
    fn push(&self, message: Message) {
        if self.queue.try_send(message).is_err() {
            self.lost.fetch_add(1, Ordering::Relaxed);
        }
    }
}
#[cfg(target_os = "macos")]
pub(crate) struct Presented(Sender, u64);
#[cfg(target_os = "macos")]
impl Presented {
    pub(crate) fn record(&self, us: u64) {
        self.0.push(Message::Presentation(self.1, us));
    }
}

pub(super) struct Stream {
    sender: Sender,
    worker: Option<thread::JoinHandle<io::Result<()>>>,
}
impl Stream {
    pub(super) fn open(dir: &Path, window: u64) -> Option<Self> {
        if std::env::var_os("XRACK_FRAME_STREAM").is_none_or(|v| v != "1") {
            return None;
        }
        let directory = dir.to_owned();
        let path = dir.join(format!("window-{}-{window}.stream.csv", std::process::id()));
        let (queue, rx) = mpsc::sync_channel(4096);
        let lost = Arc::new(AtomicU64::new(0));
        let counter = lost.clone();
        let worker = thread::Builder::new()
            .name("xrack-frame-log".into())
            .spawn(move || {
                std::fs::create_dir_all(&directory)?;
                let phases = File::create(
                    directory.join(format!("window-{}-{window}.phases.csv", std::process::id())),
                )?;
                let file = File::create(&path)?;
                write_events(
                    BufWriter::with_capacity(64 * 1024, file),
                    BufWriter::with_capacity(64 * 1024, phases),
                    rx,
                    &counter,
                )
            })
            .inspect_err(|e| eprintln!("frame stream worker: {e}"))
            .ok()?;
        Some(Self {
            sender: Sender { queue, lost },
            worker: Some(worker),
        })
    }
    #[cfg(target_os = "macos")]
    pub(super) fn presentation(&self, frame: u64) -> Presented {
        Presented(self.sender.clone(), frame)
    }
    pub(super) fn submit(&self, r: &WindowFrame, intervals: Intervals) {
        let f = &r.frame;
        self.sender.push(Message::Render(Box::new((
            [
                f.number,
                f.at_us,
                f.revision,
                r.surface[0].into(),
                r.surface[1].into(),
                r.raster[0].into(),
                r.raster[1].into(),
                r.samples.into(),
                r.draws,
                f.preparation.micros,
                f.acquire_us,
                f.draw_us,
                r.scheduling.gate_us,
                r.forward_lights.into(),
                r.pipelines.creations,
                r.pipelines.creation_ns,
                r.encoding.wall_ns.iter().sum(),
                r.encoding.thread_ns.map_or(0, |t| t.iter().sum()),
                r.adaptation[2],
                r.adaptation[3],
                r.trace[0],
                r.trace[1],
                r.trace[2],
                r.trace[3],
                r.trace[4],
                r.trace[5],
                r.trace[6],
            ],
            intervals,
        ))));
    }
}
impl Drop for Stream {
    fn drop(&mut self) {
        let _ = self.sender.queue.send(Message::Finish);
        if let Some(worker) = self.worker.take() {
            match worker.join() {
                Ok(Ok(())) => {}
                Ok(Err(e)) => eprintln!("frame stream: {e}"),
                Err(_) => eprintln!("frame stream thread panicked"),
            }
        }
    }
}
fn write_events(
    mut out: impl Write,
    mut phases: impl Write,
    rx: mpsc::Receiver<Message>,
    lost: &AtomicU64,
) -> io::Result<()> {
    writeln!(
        out,
        "kind,frame,time_us,revision,width,height,raster_width,raster_height,samples,draws,prepare_us,acquire_us,draw_us,gate_us,forward_lights,pipeline_creations,creation_ns,record_ns,thread_ns,scale_presentations,scale_switches,{}",
        super::TRACE_COLUMNS
    )?;
    Intervals::header(&mut phases)?;
    let mut finishing = false;
    loop {
        let next = if finishing {
            rx.recv_timeout(Duration::from_millis(100)).ok()
        } else {
            rx.recv().ok()
        };
        match next {
            Some(Message::Render(record)) => {
                let (row, intervals) = *record;
                intervals.write(&mut phases, row[0], row[1])?;
                write!(out, "submit")?;
                for v in row {
                    write!(out, ",{v}")?;
                }
                writeln!(out)?;
                if row[0].is_multiple_of(120) {
                    out.flush()?;
                    phases.flush()?;
                }
            }
            #[cfg(target_os = "macos")]
            Some(Message::Presentation(frame, time)) => writeln!(out, "present,{frame},{time}")?,
            Some(Message::Finish) => finishing = true,
            None => break,
        }
    }
    writeln!(out, "lost,{},0", lost.load(Ordering::Relaxed))?;
    phases.flush()?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_telemetry_counts_overflow_and_flushes_the_tail() -> io::Result<()> {
        let (tx, rx) = mpsc::sync_channel(1);
        let sender = Sender {
            queue: tx,
            lost: Arc::new(AtomicU64::new(0)),
        };
        let mut row = [0u64; 27];
        row[0] = 1;
        row[1] = 123;
        row[20..].copy_from_slice(&[1, 1, 1, 1, 1, 0, 3]);
        sender.push(Message::Render(Box::new((row, Intervals::default()))));
        sender.push(Message::Render(Box::new((row, Intervals::default()))));
        let lost = sender.lost.clone();
        drop(sender);
        let mut out = Vec::new();
        write_events(&mut out, io::sink(), rx, &lost)?;
        let csv = String::from_utf8(out).unwrap();
        assert!(csv.contains("submit,1,123,"));
        let mut lines = csv.lines();
        let header = lines.next().unwrap();
        let values = lines.next().unwrap();
        assert_eq!(header.split(',').count(), values.split(',').count());
        assert!(header.ends_with(super::super::TRACE_COLUMNS));
        assert!(values.ends_with(",1,1,1,1,1,0,3"));
        assert_eq!(csv.lines().count(), 3);
        assert!(csv.ends_with("lost,1,0\n"));
        Ok(())
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn callback_and_submission_are_joined_by_frame_not_delivery_order() -> io::Result<()> {
        let (tx, rx) = mpsc::sync_channel(4);
        tx.send(Message::Presentation(8, 4455)).unwrap();
        let mut row = [0; 27];
        row[0] = 8;
        tx.send(Message::Render(Box::new((row, Intervals::default()))))
            .unwrap();
        tx.send(Message::Finish).unwrap();
        drop(tx);
        let mut out = Vec::new();
        write_events(&mut out, io::sink(), rx, &AtomicU64::new(0))?;
        assert!(
            String::from_utf8(out)
                .unwrap()
                .contains("present,8,4455\nsubmit,8,")
        );
        Ok(())
    }
}
