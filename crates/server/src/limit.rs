//! Token buckets per client, in bounded memory.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};
use std::time::{Duration, Instant};

const PURGE_EVERY: Duration = Duration::from_secs(1);

/// An IPv6 client owns at least a /64, so the whole block counts as one.
pub fn client_key(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => IpAddr::V6(Ipv6Addr::from(u128::from(v6) & (u128::MAX << 64))),
        v4 => v4,
    }
}

#[derive(Clone, Copy)]
struct Bucket {
    tokens: f64,
    seen: Instant,
}

#[derive(Clone, Copy)]
struct Rate {
    per_second: f64,
    burst: f64,
}

impl Rate {
    fn level(self, bucket: Bucket, now: Instant) -> f64 {
        let elapsed = now.saturating_duration_since(bucket.seen).as_secs_f64();
        (bucket.tokens + elapsed * self.per_second).min(self.burst)
    }

    /// `Err` carries the whole seconds until the next token.
    fn take(self, bucket: &mut Bucket, now: Instant) -> Result<(), u64> {
        bucket.tokens = self.level(*bucket, now);
        bucket.seen = now;
        if bucket.tokens < 1.0 {
            return Err(((1.0 - bucket.tokens) / self.per_second).ceil().max(1.0) as u64);
        }
        bucket.tokens -= 1.0;
        Ok(())
    }
}

pub struct Limiter {
    rate: Rate,
    most: usize,
    clients: HashMap<IpAddr, Bucket>,
    /// Shared by new clients while the map is full.
    overflow: Bucket,
    purged: Option<Instant>,
}

impl Limiter {
    pub fn new(per_minute: u32, burst: u32, most: usize, now: Instant) -> Self {
        let rate = Rate { per_second: f64::from(per_minute.max(1)) / 60.0, burst: f64::from(burst.max(1)) };
        let overflow = Bucket { tokens: rate.burst, seen: now };
        Limiter { rate, most, clients: HashMap::new(), overflow, purged: None }
    }

    pub fn take(&mut self, client: IpAddr, now: Instant) -> Result<(), u64> {
        let rate = self.rate;
        if !self.clients.contains_key(&client) && self.clients.len() >= self.most {
            self.purge(now);
            if self.clients.len() >= self.most {
                return rate.take(&mut self.overflow, now);
            }
        }
        let bucket = self.clients.entry(client).or_insert(Bucket { tokens: rate.burst, seen: now });
        rate.take(bucket, now)
    }

    /// Forgets clients whose bucket is full again: a new one would be the same.
    fn purge(&mut self, now: Instant) {
        if self.purged.is_some_and(|at| now.saturating_duration_since(at) < PURGE_EVERY) {
            return;
        }
        self.purged = Some(now);
        let rate = self.rate;
        self.clients.retain(|_, b| rate.level(*b, now) < rate.burst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn burst_then_refill() {
        let start = Instant::now();
        let mut limiter = Limiter::new(60, 2, 10, start);
        assert_eq!(limiter.take(ip("10.0.0.1"), start), Ok(()));
        assert_eq!(limiter.take(ip("10.0.0.1"), start), Ok(()));
        assert_eq!(limiter.take(ip("10.0.0.1"), start), Err(1));
        assert_eq!(limiter.take(ip("10.0.0.2"), start), Ok(()));
        assert_eq!(limiter.take(ip("10.0.0.1"), start + Duration::from_secs(1)), Ok(()));
    }

    #[test]
    fn addresses_group_by_network() {
        assert_eq!(client_key(ip("2001:db8:1:2:3::4")), client_key(ip("2001:db8:1:2:ffff::1")));
        assert_ne!(client_key(ip("2001:db8:1:2::1")), client_key(ip("2001:db8:1:3::1")));
        assert_eq!(client_key(ip("::ffff:10.0.0.1")), ip("10.0.0.1"));
    }

    #[test]
    fn the_map_stays_bounded() {
        let start = Instant::now();
        let mut limiter = Limiter::new(60, 1, 2, start);
        for host in 1..=2 {
            assert_eq!(limiter.take(ip(&format!("10.0.0.{host}")), start), Ok(()));
        }
        assert_eq!(limiter.take(ip("10.0.0.3"), start), Ok(()));
        assert_eq!(limiter.take(ip("10.0.0.4"), start), Err(1));
        assert_eq!(limiter.clients.len(), 2);
        assert_eq!(limiter.take(ip("10.0.0.4"), start + Duration::from_secs(5)), Ok(()));
        assert_eq!(limiter.clients.len(), 1);
    }
}
