//! Asks AniList for a whole year, slowly. AniList allows only a few questions
//! a minute, and saving what the user watches is more important. So this uses
//! at most 80% of them. "Too many requests" never stops it: it waits and goes
//! on where it was.

pub mod data;
pub mod fetch;

use std::time::{Duration, Instant};
use std::{fmt, thread};

use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::Value;

use crate::anilist::{self, Error};
use crate::log;
use crate::windows::http::Response;

/// How long to wait after every problem that can go away by itself.
pub const WAITS: [Duration; 5] = [
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(30),
    Duration::from_secs(60),
    Duration::from_secs(120),
];

#[derive(Debug, Clone, PartialEq)]
pub enum Problem {
    /// AniList said no, trying again won't help.
    Refused(String),
    Other(String),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let (Problem::Refused(what) | Problem::Other(what)) = self;
        f.write_str(what)
    }
}

impl Problem {
    fn about(self, what: &str) -> Problem {
        match self {
            Problem::Refused(e) => Problem::Refused(format!("{what}: {e}")),
            Problem::Other(e) => Problem::Other(format!("{what}: {e}")),
        }
    }
}

/// The way to AniList. Tests have another one.
trait Line {
    fn send(&mut self, token: Option<&str>, query: &str, variables: &Value) -> Result<Response, Error>;
    /// How long AniList can't be asked.
    fn busy(&self) -> Duration;
    fn rest(&mut self);
    fn wait(&mut self, time: Duration);
}

struct Internet;

impl Line for Internet {
    fn send(&mut self, token: Option<&str>, query: &str, variables: &Value) -> Result<Response, Error> {
        anilist::send_big(token, query, variables.clone())
    }

    fn busy(&self) -> Duration {
        anilist::pause_left()
    }

    fn rest(&mut self) {
        anilist::rest();
    }

    fn wait(&mut self, time: Duration) {
        thread::sleep(time);
    }
}

pub struct Asker {
    line: Box<dyn Line>,
    /// How many questions a minute AniList allows.
    limit: f64,
    /// How often that was still too fast.
    slower: f64,
    last: Option<Instant>,
    pub asked: u32,
}

enum Answer<T> {
    Good(T),
    TooMany,
    /// It could work a bit later.
    NotNow(String),
}

impl Asker {
    pub fn new() -> Asker {
        Asker::with(Box::new(Internet))
    }

    fn with(line: Box<dyn Line>) -> Asker {
        Asker {
            line,
            limit: 30.0,
            slower: 0.0,
            last: None,
            asked: 0,
        }
    }

    fn pace(&self) -> Duration {
        Duration::from_secs_f64(60.0 / (0.8 * self.limit) * (1.0 + 0.5 * self.slower))
    }

    fn ask<T: DeserializeOwned>(&mut self, token: Option<&str>, query: &str, variables: Value) -> Result<T, Problem> {
        let mut waits = WAITS.into_iter();
        let mut too_many = 0;
        loop {
            if let Some(last) = self.last {
                self.line.wait(self.pace().saturating_sub(last.elapsed()));
            }
            while !self.line.busy().is_zero() {
                self.line.wait(self.line.busy() + Duration::from_secs(2));
            }
            self.last = Some(Instant::now());
            self.asked += 1;
            match self.once(token, query, &variables)? {
                Answer::Good(answer) => return Ok(answer),
                Answer::TooMany => {
                    self.slower = (self.slower + 1.0).min(3.0);
                    // The rest that AniList wants comes on top of this.
                    let wait = Duration::from_secs(30) * too_many;
                    too_many = (too_many + 1).min(4);
                    let all = (self.line.busy() + wait).as_secs_f64().ceil();
                    log::write(&format!("wrapped: AniList is busy, going on in {all} s"));
                    self.line.wait(wait);
                }
                Answer::NotNow(e) => {
                    let wait = waits.next().ok_or_else(|| Problem::Other(e.clone()))?;
                    log::write(&format!("wrapped: {e}; trying again in {} s", wait.as_secs()));
                    self.line.wait(wait);
                }
            }
        }
    }

    fn once<T: DeserializeOwned>(&mut self, token: Option<&str>, query: &str, variables: &Value) -> Result<Answer<T>, Problem> {
        #[derive(Deserialize)]
        struct Reply<T> {
            data: Option<T>,
        }
        #[derive(Deserialize)]
        struct Refusal {
            #[serde(default)]
            errors: Vec<Reason>,
        }
        #[derive(Deserialize)]
        struct Reason {
            #[serde(default)]
            message: String,
            status: Option<u32>,
        }

        let answer = match self.line.send(token, query, variables) {
            Ok(answer) => answer,
            Err(Error::TooMany) => return Ok(Answer::TooMany),
            Err(e) => return Ok(Answer::NotNow(e.to_string())),
        };
        let limit = answer.header("X-RateLimit-Limit").and_then(|n| n.parse().ok());
        self.limit = limit.filter(|n| *n >= 1.0).unwrap_or(self.limit);
        let status = answer.status;
        // 403 is also what it says while it's turned off for a while.
        if status >= 500 || matches!(status, 403 | 408) {
            return Ok(Answer::NotNow(format!("AniList answered {status}")));
        }
        let refusal = serde_json::from_slice(&answer.body).ok();
        if let Some(reason) = refusal.and_then(|r: Refusal| r.errors.into_iter().next()) {
            if reason.status == Some(429) {
                self.line.rest();
                return Ok(Answer::TooMany);
            }
            return Err(Problem::Refused(format!("AniList: {}", reason.message)));
        }
        if status != 200 {
            return Err(Problem::Other(format!("AniList answered {status}")));
        }
        match serde_json::from_slice(&answer.body) {
            Ok(Reply { data: Some(data) }) => Ok(Answer::Good(data)),
            Ok(_) => Ok(Answer::NotNow("AniList's answer is empty".into())),
            Err(e) => Ok(Answer::NotNow(format!("AniList's answer can't be read: {e}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use serde_json::json;

    use super::*;

    /// Answers the way a test wants it, and only counts how long it should
    /// have waited.
    struct Pretend<F> {
        answer: F,
        asked: u32,
        busy: Duration,
        waited: Rc<RefCell<Duration>>,
    }

    type Reply = (u32, String);

    impl<F: FnMut(u32, &Value) -> Reply> Line for Pretend<F> {
        fn send(&mut self, _: Option<&str>, _: &str, variables: &Value) -> Result<Response, Error> {
            self.asked += 1;
            let (status, body) = (self.answer)(self.asked, variables);
            if status == 429 {
                self.busy = Duration::from_secs(20);
                return Err(Error::TooMany);
            }
            Ok(Response::new(status, "X-RateLimit-Limit: 60", body.into_bytes()))
        }

        fn busy(&self) -> Duration {
            self.busy
        }

        fn rest(&mut self) {
            self.busy = Duration::from_secs(60);
        }

        fn wait(&mut self, time: Duration) {
            *self.waited.borrow_mut() += time;
            self.busy = self.busy.saturating_sub(time);
        }
    }

    fn asker(answer: impl FnMut(u32, &Value) -> Reply + 'static) -> (Asker, Rc<RefCell<Duration>>) {
        let waited = Rc::new(RefCell::new(Duration::ZERO));
        let line = Pretend {
            answer,
            asked: 0,
            busy: Duration::ZERO,
            waited: waited.clone(),
        };
        (Asker::with(Box::new(line)), waited)
    }

    #[test]
    fn waits_and_goes_on() {
        let pages = Rc::new(RefCell::new(Vec::new()));
        let all = pages.clone();
        let (mut ask, waited) = asker(move |n, variables| {
            let page = variables["p"].as_u64().unwrap();
            if page == 3 && n < 15 {
                return (429, String::new());
            }
            all.borrow_mut().push(page);
            let page = json!({"pageInfo": {"hasNextPage": page < 5}, "activities": [{"id": page, "createdAt": page}, null]});
            (200, json!({"data": {"Page": page}}).to_string())
        });
        let found = fetch::activities(&mut ask, None, 1, 0, 100).unwrap();
        assert_eq!(found.iter().map(|a| a.id).collect::<Vec<_>>(), [1, 2, 3, 4, 5]);
        // Every page came once.
        assert_eq!((&**pages.borrow(), ask.asked), (&[1, 2, 3, 4, 5][..], 17));
        assert!(*waited.borrow() > Duration::from_secs(12 * 20));
        assert_eq!((ask.limit, ask.slower), (60.0, 3.0));
    }

    #[test]
    fn problems_that_go_away() {
        let good = || json!({"data": {"ok": true}}).to_string();
        let (mut ask, _) = asker(move |n, _| match n {
            1 => (502, String::new()),
            2 => (403, json!({"errors": [{"message": "turned off", "status": 403}]}).to_string()),
            3 => (200, "<html>".into()),
            4 => (
                200,
                json!({"errors": [{"message": "Too Many Requests.", "status": 429}]}).to_string(),
            ),
            _ => (200, good()),
        });
        let answer: Value = ask.ask(None, "", json!({})).unwrap();
        assert_eq!((&answer["ok"], ask.asked), (&json!(true), 5));

        let (mut ask, waited) = asker(|_, _| (502, String::new()));
        let answer = ask.ask::<Value>(None, "", json!({}));
        assert_eq!(answer, Err(Problem::Other("AniList answered 502".into())));
        assert_eq!(ask.asked as usize, WAITS.len() + 1);
        assert!(*waited.borrow() >= WAITS.iter().sum());
    }

    #[test]
    fn refused() {
        let (mut ask, _) = asker(|_, _| {
            (
                400,
                json!({"errors": [{"message": "Invalid token", "status": 400}]}).to_string(),
            )
        });
        let answer = ask.ask::<Value>(None, "", json!({}));
        assert_eq!(answer, Err(Problem::Refused("AniList: Invalid token".into())));
        assert_eq!(ask.asked, 1);
    }
}
