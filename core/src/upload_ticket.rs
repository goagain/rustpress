//! Addresses that accept one upload without a token.
//!
//! AI assistants cannot send a file through a tool call, because they would have
//! to write out its bytes. They ask for such an address and send the file there.

use crate::auth::api_token::{hash, random_secret};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const LIFETIME: Duration = Duration::from_secs(10 * 60);
/// So that a client that never uploads cannot fill the memory
const MAX_PER_USER: usize = 100;

struct Ticket {
    user_id: i64,
    expires: Instant,
}

/// Tickets are only in memory. After a restart, clients ask for a new one.
#[derive(Default)]
pub struct UploadTickets(Mutex<HashMap<String, Ticket>>);

impl UploadTickets {
    /// Returns nothing if the user has too many unused tickets
    pub fn issue(&self, user_id: i64) -> Option<String> {
        self.issue_at(user_id, Instant::now())
    }

    /// Use up a ticket, and return the user it was made for
    pub fn redeem(&self, secret: &str) -> Option<i64> {
        self.redeem_at(secret, Instant::now())
    }

    fn issue_at(&self, user_id: i64, now: Instant) -> Option<String> {
        let mut tickets = self.0.lock().unwrap();
        tickets.retain(|_, ticket| ticket.expires > now);
        if tickets.values().filter(|t| t.user_id == user_id).count() >= MAX_PER_USER {
            return None;
        }
        let secret = random_secret();
        let expires = now + LIFETIME;
        tickets.insert(hash(&secret), Ticket { user_id, expires });
        Some(secret)
    }

    fn redeem_at(&self, secret: &str, now: Instant) -> Option<i64> {
        let ticket = self.0.lock().unwrap().remove(&hash(secret))?;
        (ticket.expires > now).then_some(ticket.user_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn works_once() {
        let tickets = UploadTickets::default();
        let secret = tickets.issue(7).unwrap();
        assert_eq!(tickets.redeem("other"), None);
        assert_eq!(tickets.redeem(&secret), Some(7));
        assert_eq!(tickets.redeem(&secret), None);
    }

    #[test]
    fn expires() {
        let tickets = UploadTickets::default();
        let now = Instant::now();
        let secret = tickets.issue_at(7, now).unwrap();
        assert_eq!(tickets.redeem_at(&secret, now + LIFETIME), None);
    }

    #[test]
    fn unused_tickets_are_limited() {
        let tickets = UploadTickets::default();
        let now = Instant::now();
        for _ in 0..MAX_PER_USER {
            tickets.issue_at(7, now).unwrap();
        }
        assert!(tickets.issue_at(7, now).is_none());
        assert!(tickets.issue_at(8, now).is_some());
        assert!(tickets.issue_at(7, now + LIFETIME).is_some());
    }
}
