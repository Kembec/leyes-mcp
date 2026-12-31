//! One connection, at most one request per interval, stop on any sign of refusal.
use anyhow::{anyhow, bail, Result};
use std::time::{Duration, Instant};

pub const BASE: &str = "https://busquedas.elperuano.pe";
const USER_AGENT: &str = "leyes-mcp/0.1";
const INTERVAL: Duration = Duration::from_millis(1050);
const RETRIES: u32 = 3;
const MAX_BODY: u64 = 40 << 20;

pub struct Client {
    agent: ureq::Agent,
    last: Option<Instant>,
    pub requests: u64,
    started: Instant,
}

impl Default for Client {
    fn default() -> Self {
        let config = ureq::Agent::config_builder()
            .user_agent(USER_AGENT)
            .timeout_global(Some(Duration::from_secs(90)))
            .http_status_as_error(false)
            .max_redirects(0)
            .build();
        Client { agent: config.into(), last: None, requests: 0, started: Instant::now() }
    }
}

impl Client {
    /// Requests per second since the client was created.
    pub fn rate(&self) -> f64 {
        self.requests as f64 / self.started.elapsed().as_secs_f64().max(1.0)
    }

    /// GET a data document. 403, 418, 429 or a non-data answer end the process; 5xx and
    /// transport errors are retried with back-off.
    pub fn get_data(&mut self, url: &str) -> Result<String> {
        let mut failure = anyhow!("no attempt");
        for attempt in 0..RETRIES {
            if attempt > 0 {
                std::thread::sleep(Duration::from_secs(20 * u64::from(attempt)));
            }
            self.pace();
            match self.agent.get(url).call() {
                Ok(mut res) => {
                    let status = res.status().as_u16();
                    if matches!(status, 403 | 418 | 429) {
                        bail!("STOP: the site refused the request with HTTP {status}: {url}");
                    }
                    if status != 200 {
                        failure = anyhow!("HTTP {status}: {url}");
                        continue;
                    }
                    match res.body_mut().with_config().limit(MAX_BODY).read_to_string() {
                        Ok(body) if body.starts_with('[') => return Ok(body),
                        Ok(_) => bail!("STOP: non-data answer (challenge or layout change): {url}"),
                        Err(e) => failure = anyhow!("{e}: {url}"),
                    }
                }
                Err(e) => failure = anyhow!("{e}: {url}"),
            }
        }
        Err(failure)
    }

    fn pace(&mut self) {
        if let Some(last) = self.last {
            std::thread::sleep(INTERVAL.saturating_sub(last.elapsed()));
        }
        self.last = Some(Instant::now());
        self.requests += 1;
    }
}
