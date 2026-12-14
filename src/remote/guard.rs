//! The PIN that signs a phone in to the remote, the stream key its event stream carries instead, and the lockout
//! that stops anyone guessing the PIN. Pure, with the clock passed in, so the lockout is tested without waiting. The
//! stage display never needs either.
use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::time::{Duration, Instant};

/// Wrong PINs from one address, each less than a minute after the one before, that make it wait.
const PER_ADDRESS: u32 = 5;
/// Wrong PINs from everyone in a minute that make every address wait, but those that signed in lately.
const OVERALL: usize = 30;
/// How long a blocked address waits, and the window both counts look at.
const WAIT: Duration = Duration::from_secs(60);
/// An address that gave the right PIN this recently isn't held back by other addresses' wrong ones.
const TRUSTED: Duration = Duration::from_secs(3600);

/// 64 bits from the system's randomness.
fn random() -> u64 {
    let mut bytes = [0u8; 8];
    match getrandom::fill(&mut bytes) {
        Ok(()) => u64::from_le_bytes(bytes),
        // Never seen: std's hasher keys come from the system's randomness too.
        Err(_) => std::hash::BuildHasher::hash_one(&std::collections::hash_map::RandomState::new(), Instant::now()),
    }
}

/// Six random digits, from the system's randomness.
pub fn new_pin() -> String {
    format!("{:06}", random() % 1_000_000)
}

/// A phone's event stream key: 128 random bits, as hex.
fn new_key() -> String {
    format!("{:016x}{:016x}", random(), random())
}

/// Why a request isn't let in.
#[derive(Debug, PartialEq)]
pub enum Denied {
    /// No PIN, or a wrong one.
    Wrong,
    /// One this computer had before: the phone is told the PIN has changed, and it isn't counted as a guess.
    Changed,
    /// Too many wrong PINs: try again after this long.
    Wait(Duration),
}

/// One address's wrong tries.
struct Tries {
    count: u32,
    last: Instant,
    until: Option<Instant>,
}

pub struct Guard {
    pin: String,
    /// What a signed-in phone's event stream carries in its address (`?key=`) instead of the PIN: a browser opens
    /// a stream with a plain GET, which a page on another site can send too, so a PIN there could be guessed, or
    /// make an address wait, from anywhere. The `hello` answer gives it; a new one comes with each PIN.
    key: String,
    /// Recent PINs, newest last.
    old: Vec<String>,
    tries: HashMap<IpAddr, Tries>,
    /// Every wrong PIN in the last minute, oldest first.
    wrong: VecDeque<Instant>,
    /// When each address last gave the right PIN.
    good: HashMap<IpAddr, Instant>,
}

impl Guard {
    pub fn new(pin: String) -> Guard {
        Guard { pin, key: new_key(), old: vec![], tries: HashMap::new(), wrong: VecDeque::new(), good: HashMap::new() }
    }

    /// The stream key `hello` gives a phone that has the PIN.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// Whether `key` is this PIN's stream key. A wrong one is never a guess at the PIN: it is 128 random bits, and
    /// counting it would let any page lock the phones out.
    pub fn key_is(&self, key: &str) -> bool {
        same(key, &self.key)
    }

    /// Whether `from` gave the right PIN lately (since the PIN last changed): its connections get the share kept
    /// for phones ([server](super::server)).
    pub fn trusted(&self, from: IpAddr, now: Instant) -> bool {
        self.good.get(&from).is_some_and(|&at| now.duration_since(at) < TRUSTED)
    }

    /// A new PIN: every phone has to sign in again.
    pub fn set_pin(&mut self, pin: String) {
        if pin == self.pin {
            return;
        }
        self.old.push(std::mem::replace(&mut self.pin, pin));
        self.key = new_key();
        if self.old.len() > 4 {
            self.old.remove(0);
        }
        self.good.clear();
    }

    /// Lets in a request from `from` that gave `pin`, or says why not. A missing PIN isn't a guess: a web page on
    /// another site can send a request without one, and must not be able to lock the phones out that way.
    pub fn check(&mut self, from: IpAddr, pin: Option<&str>, now: Instant) -> Result<(), Denied> {
        self.forget(now);
        if let Some(wait) = self.waiting(from, now) {
            return Err(Denied::Wait(wait));
        }
        let Some(pin) = pin else { return Err(Denied::Wrong) };
        if !self.pin.is_empty() && same(pin, &self.pin) {
            self.good.insert(from, now);
            return Ok(());
        }
        if self.old.iter().any(|old| same(pin, old)) {
            return Err(Denied::Changed);
        }
        self.wrong.push_back(now);
        let tries = self.tries.entry(from).or_insert(Tries { count: 0, last: now, until: None });
        if now.duration_since(tries.last) >= WAIT {
            tries.count = 0;
        }
        tries.count += 1;
        tries.last = now;
        if tries.count >= PER_ADDRESS {
            (tries.count, tries.until) = (0, Some(now + WAIT));
        }
        Err(self.waiting(from, now).map_or(Denied::Wrong, Denied::Wait))
    }

    fn waiting(&self, from: IpAddr, now: Instant) -> Option<Duration> {
        let own = self.tries.get(&from).and_then(|t| t.until).filter(|&until| until > now);
        let trusted = self.good.contains_key(&from);
        let everyone = self.wrong.front().filter(|_| self.wrong.len() >= OVERALL && !trusted).map(|&first| first + WAIT);
        own.max(everyone).map(|until| until - now)
    }

    /// Drops what no longer counts, so a stream of addresses can't fill memory.
    fn forget(&mut self, now: Instant) {
        while self.wrong.front().is_some_and(|&at| now.duration_since(at) >= WAIT) {
            self.wrong.pop_front();
        }
        self.tries.retain(|_, t| now.duration_since(t.last) < WAIT || t.until.is_some_and(|until| until > now));
        self.good.retain(|_, &mut at| now.duration_since(at) < TRUSTED);
    }
}

/// Compares in the same time whatever the PIN, so timing tells a guesser nothing.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::{Denied, Guard, new_key, new_pin};
    use std::net::IpAddr;
    use std::time::{Duration, Instant};

    fn ip(n: u8) -> IpAddr {
        IpAddr::from([192, 168, 1, n])
    }

    #[test]
    fn a_pin_is_six_digits() {
        for _ in 0..50 {
            let pin = new_pin();
            assert!(pin.len() == 6 && pin.bytes().all(|b| b.is_ascii_digit()), "{pin}");
        }
        assert_ne!((new_pin(), new_pin(), new_pin()), (new_pin(), new_pin(), new_pin()));
    }

    #[test]
    fn the_right_pin_lets_in_and_a_missing_one_never_counts() {
        let (mut guard, now) = (Guard::new("123456".into()), Instant::now());
        assert_eq!(guard.check(ip(2), Some("123456"), now), Ok(()));
        assert_eq!(guard.check(ip(2), Some("12345"), now), Err(Denied::Wrong));
        assert_eq!(guard.check(ip(2), Some("1234567"), now), Err(Denied::Wrong));
        for _ in 0..100 {
            assert_eq!(guard.check(ip(3), None, now), Err(Denied::Wrong));
        }
        assert_eq!(guard.check(ip(3), Some("123456"), now), Ok(()));
        // No PIN set yet: nobody gets in, not even with an empty one.
        assert_eq!(Guard::new(String::new()).check(ip(2), Some(""), now), Err(Denied::Wrong));
    }

    #[test]
    fn five_wrong_pins_block_that_address_for_a_minute() {
        let (mut guard, start) = (Guard::new("123456".into()), Instant::now());
        let at = |s: u64| start + Duration::from_secs(s);
        for s in 0..4 {
            assert_eq!(guard.check(ip(2), Some("000000"), at(s)), Err(Denied::Wrong));
        }
        assert_eq!(guard.check(ip(2), Some("000000"), at(4)), Err(Denied::Wait(Duration::from_secs(60))));
        // Even the right PIN waits, with the time left to show; another address doesn't.
        assert_eq!(guard.check(ip(2), Some("123456"), at(34)), Err(Denied::Wait(Duration::from_secs(30))));
        assert_eq!(guard.check(ip(3), Some("123456"), at(34)), Ok(()));
        assert_eq!(guard.check(ip(2), Some("123456"), at(64)), Ok(()));
        // Wrong tries a minute apart are not in a row.
        for s in [100, 200, 300, 400, 500, 600] {
            assert_eq!(guard.check(ip(4), Some("000000"), at(s)), Err(Denied::Wrong));
        }
    }

    #[test]
    fn many_wrong_pins_from_everywhere_hold_back_new_addresses_only() {
        let (mut guard, start) = (Guard::new("123456".into()), Instant::now());
        assert_eq!(guard.check(ip(200), Some("123456"), start), Ok(()));
        // 30 addresses, one guess each.
        for n in 0..29 {
            assert_eq!(guard.check(ip(n), Some("000000"), start), Err(Denied::Wrong));
        }
        assert!(matches!(guard.check(ip(29), Some("000000"), start), Err(Denied::Wait(_))));
        let later = start + Duration::from_secs(10);
        assert_eq!(guard.check(ip(100), Some("123456"), later), Err(Denied::Wait(Duration::from_secs(50))));
        // A phone that signed in lately carries on.
        assert_eq!(guard.check(ip(200), Some("123456"), later), Ok(()));
        assert_eq!(guard.check(ip(100), Some("123456"), start + Duration::from_secs(60)), Ok(()));
    }

    #[test]
    fn a_replaced_pin_says_so_and_is_no_guess() {
        let (mut guard, now) = (Guard::new("123456".into()), Instant::now());
        assert_eq!(guard.check(ip(2), Some("123456"), now), Ok(()));
        guard.set_pin("654321".into());
        for _ in 0..20 {
            assert_eq!(guard.check(ip(2), Some("123456"), now), Err(Denied::Changed));
        }
        assert_eq!(guard.check(ip(2), Some("654321"), now), Ok(()));
    }

    #[test]
    fn the_stream_key_is_random_changes_with_the_pin_and_is_no_guess() {
        let key = new_key();
        assert!(key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit()), "{key}");
        assert_ne!(new_key(), new_key());
        let (mut guard, now) = (Guard::new("123456".into()), Instant::now());
        let first = guard.key().to_string();
        assert!(guard.key_is(&first) && !guard.key_is("") && !guard.key_is(&first[1..]));
        // Wrong keys never count towards the lockout.
        for _ in 0..100 {
            assert!(!guard.key_is("00000000000000000000000000000000"));
        }
        assert_eq!(guard.check(ip(2), Some("123456"), now), Ok(()));
        assert!(guard.trusted(ip(2), now) && !guard.trusted(ip(3), now));
        // The same PIN again keeps it; a new one makes a new key and trusts nobody yet.
        guard.set_pin("123456".into());
        assert!(guard.key_is(&first));
        guard.set_pin("654321".into());
        assert!(!guard.key_is(&first) && !guard.trusted(ip(2), now));
    }
}
