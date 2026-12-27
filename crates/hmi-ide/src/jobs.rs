//! Work beside the window: network requests and OPC UA.

use egui::Context;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// Something running whose result is picked up by a later frame.
pub struct Job<T>(Receiver<T>);

impl<T: Send + 'static> Job<T> {
    /// Runs blocking work on a thread.
    pub fn thread(ctx: &Context, f: impl FnOnce() -> T + Send + 'static) -> Job<T> {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(f());
            ctx.request_repaint();
        });
        Job(rx)
    }

    pub fn task(ctx: &Context, rt: &tokio::runtime::Runtime, f: impl Future<Output = T> + Send + 'static) -> Job<T> {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        rt.spawn(async move {
            let _ = tx.send(f.await);
            ctx.request_repaint();
        });
        Job(rx)
    }
}

/// The result once it is there; the job is then over. `Err` if it broke off.
pub fn finished<T>(job: &mut Option<Job<T>>) -> Option<Result<T, String>> {
    let r = match job.as_ref()?.0.try_recv() {
        Ok(v) => Ok(v),
        Err(TryRecvError::Empty) => return None,
        Err(TryRecvError::Disconnected) => Err("it broke off unexpectedly".to_string()),
    };
    *job = None;
    Some(r)
}
