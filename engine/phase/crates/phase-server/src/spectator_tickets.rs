//! Spectating behind the team's sign-in.
//!
//! A game code alone used to let anyone who had it watch the game. When this
//! server reports to a team workspace (`PHASE_WORKSPACE_TOKEN` is set), a
//! spectator must also present a ticket the workspace issued to a signed-in
//! profile for that game. The game client asks the workspace for one
//! (`GET /api/auth/spectate-ticket?game=<code>`, behind the same sign-in as the
//! client itself) just before it sends `SpectatorJoin`.
//!
//! A ticket is `v1.<expiry, ms since the epoch>.<HMAC-SHA256, hex>.<profile name>`.
//! The MAC is keyed with the workspace token and covers `phase-spectate.v1`, the
//! game code, the expiry and the name, one per line, so a ticket is good for one
//! game, for minutes, and only as the profile it names. The workspace signs it
//! in `server/auth.ts` (`spectateTicket`).

use std::sync::Arc;

use hmac::{Hmac, Mac};
use sha2::Sha256;

const TOKEN_ENV: &str = "PHASE_WORKSPACE_TOKEN";
const DOMAIN: &str = "phase-spectate.v1";
/// The workspace issues tickets for five minutes. One that runs longer than
/// this was not issued by it, or the two clocks disagree too much to trust it.
const MAX_LIFETIME_MS: u64 = 10 * 60 * 1000;

type HmacSha256 = Hmac<Sha256>;

/// The key spectator tickets are checked with.
#[derive(Clone)]
pub struct SpectatorTickets {
    key: Arc<[u8]>,
}

impl std::fmt::Debug for SpectatorTickets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SpectatorTickets(..)")
    }
}

/// Why a spectator was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TicketRefusal {
    /// No ticket came with the request.
    Missing,
    /// The ticket is not in the `v1` shape.
    Malformed,
    /// The ticket was not signed with this server's key, or names another game
    /// or profile than it was signed for.
    Forged,
    /// The ticket is out of date, or runs implausibly long.
    Expired,
}

impl TicketRefusal {
    /// What the spectator is told.
    pub fn message(self) -> &'static str {
        match self {
            Self::Missing => "Watching a game needs a team sign-in.",
            Self::Malformed | Self::Forged => {
                "That spectator ticket is not valid. Sign in to the team site and try again."
            }
            Self::Expired => "That spectator ticket has run out. Try again.",
        }
    }
}

impl SpectatorTickets {
    pub fn new(key: &str) -> Self {
        Self {
            key: Arc::from(key.as_bytes()),
        }
    }

    /// The key from `PHASE_WORKSPACE_TOKEN`, trimmed, if it is set. Without it
    /// spectating stays open to anyone with a game code.
    pub fn from_env() -> Option<Self> {
        std::env::var(TOKEN_ENV)
            .ok()
            .map(|token| token.trim().to_string())
            .filter(|token| !token.is_empty())
            .map(|token| Self::new(&token))
    }

    fn mac(&self, game_code: &str, expiry_ms: u64, name: &str) -> HmacSha256 {
        let mut mac =
            HmacSha256::new_from_slice(&self.key).expect("HMAC-SHA256 takes a key of any length");
        mac.update(format!("{DOMAIN}\n{game_code}\n{expiry_ms}\n{name}").as_bytes());
        mac
    }

    /// The ticket the workspace would issue: the format's reference, for tests.
    #[cfg(test)]
    pub fn issue(&self, game_code: &str, name: &str, expiry_ms: u64) -> String {
        let tag = self.mac(game_code, expiry_ms, name).finalize().into_bytes();
        let hex: String = tag.iter().map(|byte| format!("{byte:02x}")).collect();
        format!("v1.{expiry_ms}.{hex}.{name}")
    }

    /// The profile `ticket` lets watch `game_code` at `now_ms`.
    pub fn verify(
        &self,
        ticket: Option<&str>,
        game_code: &str,
        now_ms: u64,
    ) -> Result<String, TicketRefusal> {
        let ticket = ticket.ok_or(TicketRefusal::Missing)?;
        let rest = ticket.strip_prefix("v1.").ok_or(TicketRefusal::Malformed)?;
        let (expiry, rest) = rest.split_once('.').ok_or(TicketRefusal::Malformed)?;
        // The name comes last and may itself hold dots.
        let (tag, name) = rest.split_once('.').ok_or(TicketRefusal::Malformed)?;
        let expiry_ms: u64 = expiry.parse().map_err(|_| TicketRefusal::Malformed)?;
        let tag = decode_hex(tag).ok_or(TicketRefusal::Malformed)?;
        if name.is_empty() {
            return Err(TicketRefusal::Malformed);
        }
        self.mac(game_code, expiry_ms, name)
            .verify_slice(&tag)
            .map_err(|_| TicketRefusal::Forged)?;
        if expiry_ms <= now_ms || expiry_ms - now_ms > MAX_LIFETIME_MS {
            return Err(TicketRefusal::Expired);
        }
        Ok(name.to_string())
    }
}

fn decode_hex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_799_999_900_000;

    fn tickets() -> SpectatorTickets {
        SpectatorTickets::new("spectate-test-key")
    }

    #[test]
    fn checks_the_ticket_the_workspace_signs() {
        // The same vector is in the workspace's test/auth.test.ts.
        let ticket = "v1.1800000000000.88fe5377f191a519399543d291f3d14ef809ff38357f332a6e7be7b71d49f238.Dana O'Neil-2.0";
        assert_eq!(
            tickets().issue("ABC123", "Dana O'Neil-2.0", 1_800_000_000_000),
            ticket
        );
        assert_eq!(
            tickets().verify(Some(ticket), "ABC123", NOW),
            Ok("Dana O'Neil-2.0".to_string())
        );
    }

    #[test]
    fn a_ticket_is_for_one_game_one_profile_and_a_few_minutes() {
        let ticket = tickets().issue("ABC123", "Dave", NOW + 60_000);
        assert_eq!(
            tickets().verify(Some(&ticket), "ABC123", NOW),
            Ok("Dave".into())
        );
        assert_eq!(
            tickets().verify(Some(&ticket), "XYZ789", NOW),
            Err(TicketRefusal::Forged)
        );
        let renamed = ticket.replace(".Dave", ".Sam");
        assert_eq!(
            tickets().verify(Some(&renamed), "ABC123", NOW),
            Err(TicketRefusal::Forged)
        );
        assert_eq!(
            SpectatorTickets::new("another key").verify(Some(&ticket), "ABC123", NOW),
            Err(TicketRefusal::Forged)
        );
        assert_eq!(
            tickets().verify(Some(&ticket), "ABC123", NOW + 60_000),
            Err(TicketRefusal::Expired)
        );
        let too_long = tickets().issue("ABC123", "Dave", NOW + MAX_LIFETIME_MS + 1);
        assert_eq!(
            tickets().verify(Some(&too_long), "ABC123", NOW),
            Err(TicketRefusal::Expired)
        );
    }

    #[test]
    fn refuses_a_missing_or_malformed_ticket() {
        let t = tickets();
        assert_eq!(t.verify(None, "ABC123", NOW), Err(TicketRefusal::Missing));
        for bad in [
            "",
            "v2.1800000000000.00.Dave",
            "v1.soon.00.Dave",
            "v1.1800000000000.zz.Dave",
            "v1.1800000000000.abc.Dave",
            "v1.1800000000000.00.",
            "v1.1800000000000",
        ] {
            assert_eq!(
                t.verify(Some(bad), "ABC123", NOW),
                Err(TicketRefusal::Malformed),
                "{bad:?}"
            );
        }
    }
}
