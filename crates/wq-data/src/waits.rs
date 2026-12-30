//! How long a job waits for BaoStock while it cannot be used, and what it tells whoever started it: BaoStock is asked
//! again after 1, 2, 5 and 10 minutes, then every 15, for 12 hours. Each time costs one login and one request.

use std::time::Duration;

use wq_source::{Again, Error, Trouble};

use crate::update::{Failure, Result, Watch};

const MINUTE: Duration = Duration::from_secs(60);
/// The waits one after the other; the last one goes on.
const WAITS: [Duration; 5] = [
    MINUTE,
    MINUTE.saturating_mul(2),
    MINUTE.saturating_mul(5),
    MINUTE.saturating_mul(10),
    MINUTE.saturating_mul(15),
];
/// The longest a job waits in all: a night.
const LONGEST: Duration = MINUTE.saturating_mul(12 * 60);
/// While BaoStock has as many logins as it takes: how long, and how often.
const FULL: (Duration, u32) = (MINUTE.saturating_mul(5), 3);
/// After the login was taken twice, by another program or by BaoStock itself: how long, and how often in one job.
const TAKEN: (Duration, u32) = (MINUTE.saturating_mul(15), 3);

/// A wait for BaoStock.
#[derive(Clone, Debug, PartialEq)]
pub struct Wait {
    pub trouble: Trouble,
    /// BaoStock's own error code.
    pub number: Option<String>,
    /// Until BaoStock is asked again, and until the job gives up.
    pub time: Duration,
    pub longest: Duration,
}

/// The waits of one request so far; those for a login that was taken are the whole job's.
#[derive(Default)]
pub(crate) struct Waits {
    /// Those for a server that cannot be reached, how long they took, and those for one that takes no more logins.
    tries: u32,
    waited: Duration,
    full: u32,
    taken: u32,
}

impl Waits {
    /// Before another request is asked.
    pub fn begin(&mut self) {
        *self = Waits {
            taken: self.taken,
            ..Waits::default()
        };
    }

    /// The wait after an error; None where another would be no use.
    fn next(&mut self, error: &Error) -> Option<Wait> {
        let trouble = error.trouble()?;
        let (time, longest) = match error {
            Error::ManyLogins { wait } => (*wait, *wait),
            error if error.again() == Again::Never => return None,
            _ if trouble == Trouble::LoginFull => counted(FULL, &mut self.full)?,
            _ if trouble == Trouble::TakenOver => counted(TAKEN, &mut self.taken)?,
            _ => {
                let left = LONGEST.checked_sub(self.waited).filter(|left| !left.is_zero())?;
                let time = WAITS[(self.tries as usize).min(WAITS.len() - 1)].min(left);
                self.tries += 1;
                (time, left)
            }
        };
        Some(Wait {
            trouble,
            number: error.code().map(String::from),
            time,
            longest,
        })
    }

    /// Waits after a request failed, until it is to be sent again; its failure where it is not.
    pub fn after(&mut self, error: Error, watch: &dyn Watch) -> Result<Duration> {
        let Some(wait) = self.next(&error) else {
            return Err(Failure::Source(error));
        };
        let waited = watch.hold(&wait).ok_or(Failure::Stopped)?;
        if error.again() == Again::Soon {
            self.waited += waited;
        }
        Ok(waited)
    }
}

/// One more wait of so long, and how long those left take; None once there were as many as may be.
fn counted((time, most): (Duration, u32), had: &mut u32) -> Option<(Duration, Duration)> {
    let left = most.checked_sub(*had).filter(|left| *left > 0)?;
    *had += 1;
    Some((time, time * left))
}

#[cfg(test)]
mod tests {
    use wq_source::NetworkKind;

    use super::*;

    const HOUR: u64 = 60;

    fn unreachable() -> Error {
        Error::Network {
            kind: NetworkKind::Connect,
            detail: String::new(),
        }
    }

    fn code(code: &str) -> Error {
        Error::Server {
            method: "login".into(),
            code: code.into(),
            message: String::new(),
        }
    }

    /// Every wait in minutes, each taking as long as it says.
    fn waits(error: &Error) -> Vec<(u64, u64)> {
        let mut waits = Waits::default();
        let next = || {
            let wait = waits.next(error)?;
            if error.again() == Again::Soon {
                waits.waited += wait.time;
            }
            Some((wait.time.as_secs() / 60, wait.longest.as_secs() / 60))
        };
        std::iter::from_fn(next).take(100).collect()
    }

    /// 1, 2, 5 and 10 make 18 minutes; 46 times 15 more make 708, and the last wait is what is left of 720.
    #[test]
    fn a_server_that_cannot_be_reached_is_asked_ever_less_often_for_twelve_hours() {
        let found = waits(&unreachable());
        assert_eq!(
            found[..6],
            [(1, 12 * HOUR), (2, 719), (5, 717), (10, 712), (15, 702), (15, 687)]
        );
        assert_eq!((found.len(), found[found.len() - 1]), (4 + 46 + 1, (12, 12)));
    }

    #[test]
    fn a_server_full_of_logins_is_asked_three_times_more_and_one_that_says_no_never() {
        assert_eq!(waits(&code("10001005")), [(5, 15), (5, 10), (5, 5)]);
        for never in ["10001011", "10001004", "10001002", "10004012"] {
            assert_eq!(waits(&code(never)), [], "{never}");
        }
        assert_eq!(waits(&Error::DayLimit), []);
    }

    /// Taken twice at one request and twice at another: the third time of the second one is the job's last.
    #[test]
    fn a_login_that_is_taken_is_tried_again_three_times_in_a_job() {
        let mut waits = Waits::default();
        let mut next = |request: &str| {
            if request == "another" {
                waits.begin();
            }
            waits
                .next(&Error::TakenOver)
                .map(|wait| (wait.time.as_secs() / 60, wait.longest.as_secs() / 60))
        };
        let found = ["one", "one", "another", "another"].map(&mut next);
        assert_eq!(found, [Some((15, 45)), Some((15, 30)), Some((15, 15)), None]);
    }
}
