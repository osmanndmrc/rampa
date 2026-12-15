//! Downloads into memory with the system's own networking.

use std::sync::mpsc;
use std::time::Duration;

use anyhow::{Context, anyhow, bail};
use block2::RcBlock;
use objc2_foundation::{
    NSData, NSError, NSHTTPURLResponse, NSString, NSURL, NSURLResponse, NSURLSession,
    NSURLSessionConfiguration,
};

/// Limit for a whole download, also on slow connections.
const TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// Blocks until the file is there, so this must not run on the main thread.
pub fn get(address: &str) -> anyhow::Result<Vec<u8>> {
    let url = NSURL::URLWithString(&NSString::from_str(address))
        .with_context(|| format!("{address} is not an address"))?;
    // Keeps no cookies and no cache.
    let configuration = NSURLSessionConfiguration::ephemeralSessionConfiguration();
    configuration.setTimeoutIntervalForResource(TIMEOUT.as_secs_f64());
    let session = NSURLSession::sessionWithConfiguration(&configuration);

    let (sender, receiver) = mpsc::channel();
    let finished = RcBlock::new(
        move |data: *mut NSData, response: *mut NSURLResponse, error: *mut NSError| {
            // SAFETY: the session passes null or objects that are valid for
            // the block's duration.
            let answer = unsafe { answer(data.as_ref(), response.as_ref(), error.as_ref()) };
            // Nobody waits any more after a timeout.
            let _ = sender.send(answer);
        },
    );
    // SAFETY: the block only owns a channel, which may be used on any thread.
    let task = unsafe { session.dataTaskWithURL_completionHandler(&url, &finished) };
    task.resume();
    // The session would otherwise never be released.
    session.finishTasksAndInvalidate();
    receiver
        .recv_timeout(TIMEOUT + Duration::from_secs(10))
        .context("the download never finished")?
        .with_context(|| format!("cannot download {address}"))
}

fn answer(
    data: Option<&NSData>,
    response: Option<&NSURLResponse>,
    error: Option<&NSError>,
) -> anyhow::Result<Vec<u8>> {
    if let Some(error) = error {
        return Err(anyhow!("{}", error.localizedDescription()));
    }
    let status = response
        .and_then(|response| response.downcast_ref::<NSHTTPURLResponse>())
        .map(NSHTTPURLResponse::statusCode);
    if status != Some(200) {
        bail!("the server answered with status {status:?}");
    }
    Ok(data.context("the answer is empty")?.to_vec())
}
