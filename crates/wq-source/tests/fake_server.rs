//! The client against the fake server: paging, zlib, CRC, timeouts, closed connections, lost sessions, retries, the
//! one-session lock and the raw cache. Every number is synthetic.

use std::sync::Mutex;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use wq_source::fake::{Action, FakeServer, Fault, MESSAGE_ERROR, STOCKS, Synthetic};
use wq_source::protocol::{Cut, PAGE_ROWS, encode_request, msg_type, reply_body};
use wq_source::query::HISTORY_FIELDS;
use wq_source::{
    Config, Connection, Error, FetchOptions, Ledger, Limits, NetworkKind, Part, Pause, Query, RawCache, Session,
    Trouble, check,
};

fn session(server: &FakeServer) -> Session {
    Session::open(server.config()).expect("login to the fake server")
}

/// The page numbers of every request of `method`, in order.
fn pages(server: &FakeServer, method: &str) -> Vec<String> {
    server
        .requests()
        .iter()
        .filter(|r| r.method() == method)
        .map(|r| r.fields[2].clone())
        .collect()
}

fn calendar_days(start: &str, end: &str) -> usize {
    Synthetic::default().answer(&Query::trade_dates(start, end)).rows.len()
}

#[test]
fn pages_are_read_until_a_short_page() {
    let server = FakeServer::start();
    let mut s = session(&server);
    let table = s.query(&Query::trade_dates("2010-01-01", "2021-03-24")).unwrap();
    let days = calendar_days("2010-01-01", "2021-03-24");
    assert!(days > 2 * PAGE_ROWS && days < 3 * PAGE_ROWS);
    assert_eq!(table.len(), days);
    assert_eq!(table.fields, ["calendar_date", "is_trading_day"]);
    assert_eq!(table.rows[0][0], "2010-01-01");
    assert_eq!(table.rows[days - 1][0], "2021-03-24");
    assert_eq!(pages(&server, "query_trade_dates"), ["1", "2", "3"]);
}

#[test]
fn a_full_last_page_asks_for_one_more() {
    let server = FakeServer::start();
    let mut s = session(&server);
    let mut told = Vec::new();
    let fetched = s.fetch(&Query::stock_basic(), &mut |rows| told.push(rows)).unwrap();
    assert_eq!(fetched.table.len(), STOCKS + 3);
    assert_eq!(fetched.table.len(), 2 * PAGE_ROWS);
    assert_eq!(pages(&server, "query_stock_basic"), ["1", "2", "3"]);
    assert_eq!(fetched.frames.len(), 3);
    assert_eq!(told, [2000, 4000]);
    // Requests: login, three pages.
    assert_eq!(s.stats().requests, 4);
}

#[test]
fn whole_market_replies_are_never_paged() {
    let server = FakeServer::start();
    let mut s = session(&server);
    let snapshot = s.query(&Query::daily_snapshot("2024-03-01")).unwrap();
    assert!(snapshot.len() > PAGE_ROWS, "{}", snapshot.len());
    assert_eq!(snapshot.fields.len(), 18);
    assert!(snapshot.records().all(|r| r.get("date") == Some("2024-03-01")));
    let events = s.query(&Query::daily_adjust_factor("2024-03-01")).unwrap();
    assert_eq!(
        events.fields,
        [
            "code",
            "dividOperateDate",
            "foreAdjustFactor",
            "backAdjustFactor",
            "adjustFactor"
        ]
    );
    assert_eq!(server.count("query_daily_history_k_AStock"), 1);
    assert_eq!(server.count("query_daily_adjust_factor"), 1);
}

#[test]
fn compressed_history_comes_in_pages() {
    let server = FakeServer::start();
    let mut s = session(&server);
    let bars = s
        .query(&Query::daily_bars(
            "sh.600000",
            HISTORY_FIELDS,
            "2010-01-01",
            "2021-12-31",
        ))
        .unwrap();
    assert!(bars.len() > PAGE_ROWS && bars.len() < 2 * PAGE_ROWS, "{}", bars.len());
    assert_eq!(pages(&server, "query_history_k_data_plus"), ["1", "2"]);
    assert_eq!(bars.fields.join(","), HISTORY_FIELDS);
    let dates: Vec<&str> = bars.records().map(|r| r.get("date").unwrap()).collect();
    assert!(dates.windows(2).all(|w| w[0] < w[1]));
    assert!(bars.records().all(|r| r.get("code") == Some("sh.600000")));
    // A suspended day has no prices but keeps its preclose.
    let halted = bars
        .records()
        .find(|r| r.get("tradestatus") == Some("0"))
        .expect("a suspended day");
    assert_eq!(halted.get("close"), Some(""));
    assert_ne!(halted.get("preclose"), Some(""));
    let index = s.query(&Query::daily_bars(
        "sh.000300",
        "date,code,open,high,low,close,volume,amount",
        "2024-01-01",
        "2024-12-31",
    ));
    assert!(index.unwrap().len() > 200);
}

#[test]
fn whitespace_inside_names_goes_as_in_python() {
    let server = FakeServer::start();
    let mut s = session(&server);
    let basic = s.query(&Query::stock_basic()).unwrap();
    let name = |row: usize| basic.rows[row][1].as_str();
    assert_eq!(name(0), "合成0A"); // a literal space is removed
    assert_eq!(name(11), "*ST合成11"); // a literal U+3000 (odd row) is removed
    assert_eq!(name(22), "*ST合成\u{3000}22"); // an escaped one (even row) stays
    assert_eq!(name(13), "合成\"13\"");
    assert_eq!(name(17), "合成\\17");
    assert_eq!(basic.rows[STOCKS][0], "sh.000001");
    assert_eq!(basic.rows[STOCKS][4], "2");
}

#[test]
fn empty_answers() {
    let server = FakeServer::start();
    let mut s = session(&server);
    // A day not yet published: blank data.
    let later = s.query(&Query::daily_snapshot("2026-12-14")).unwrap();
    assert!(later.is_empty());
    assert_eq!(later.fields.len(), 18);
    // A code without events: {"record": []}.
    let none = s
        .query(&Query::adjust_factor("sh.688001", "1990-12-19", "2026-12-11"))
        .unwrap();
    assert!(none.is_empty());
    assert_eq!(none.fields.len(), 5);
    let some = s
        .query(&Query::adjust_factor("sh.600000", "1990-12-19", "2026-12-11"))
        .unwrap();
    assert!(!some.is_empty());
}

#[test]
fn a_broken_zlib_stream_is_retried_on_a_new_connection() {
    let server = FakeServer::start();
    server.fault(Fault::new("query_history_k_data_plus", Action::CorruptZlib));
    let mut s = session(&server);
    let bars = s
        .query(&Query::daily_bars(
            "sh.600000",
            HISTORY_FIELDS,
            "2024-01-01",
            "2024-12-31",
        ))
        .unwrap();
    assert!(!bars.is_empty());
    assert_eq!(s.stats().retries, 1);
    assert_eq!(s.stats().logins, 2);
    assert!(s.stats().errors[0].contains("zlib"), "{:?}", s.stats().errors);
}

#[test]
fn retries_run_out() {
    let server = FakeServer::start();
    server.fault(Fault::new("query_history_k_data_plus", Action::CorruptZlib).times(4));
    let config = Config {
        waits: [20, 40, 80].map(Duration::from_millis).to_vec(),
        ..server.config()
    };
    let mut s = Session::open(config).unwrap();
    let started = Instant::now();
    let error = s
        .query(&Query::daily_bars(
            "sh.600000",
            HISTORY_FIELDS,
            "2024-01-01",
            "2024-12-31",
        ))
        .unwrap_err();
    assert!(matches!(error, Error::Protocol(_)), "{error}");
    // One try and three retries, after 20, 40 and 80 ms.
    assert_eq!(server.count("query_history_k_data_plus"), 4);
    assert!(started.elapsed() >= Duration::from_millis(140));
    assert_eq!(s.stats().retries, 3);
    assert_eq!(s.stats().errors.len(), 4);
}

#[test]
fn a_silent_server_times_out() {
    let server = FakeServer::start();
    server.fault(Fault::new("query_trade_dates", Action::Stall));
    let config = Config {
        timeout: Duration::from_millis(300),
        ..server.config()
    };
    let mut s = Session::open(config).unwrap();
    let started = Instant::now();
    let table = s.query(&Query::trade_dates("2024-01-01", "2024-12-31")).unwrap();
    assert_eq!(table.len(), 366);
    assert!(started.elapsed() >= Duration::from_millis(300));
    assert!(s.stats().errors[0].contains("in time"), "{:?}", s.stats().errors);
    assert_eq!(s.stats().logins, 2);

    server.fault(Fault::new("query_trade_dates", Action::Stall).times(4));
    let error = s.query(&Query::trade_dates("2024-01-01", "2024-12-31")).unwrap_err();
    assert!(
        matches!(
            error,
            Error::Network {
                kind: NetworkKind::Timeout,
                ..
            }
        ),
        "{error}"
    );
}

#[test]
fn a_closed_connection_fails_at_once() {
    let server = FakeServer::start();
    let config = Config {
        timeout: Duration::from_secs(30),
        ..server.config()
    };
    let mut s = Session::open(config).unwrap();
    server.fault(Fault::new("query_trade_dates", Action::Close));
    server.fault(Fault::new("query_hs300_stocks", Action::CloseMidReply));
    let started = Instant::now();
    assert_eq!(
        s.query(&Query::trade_dates("2024-01-01", "2024-12-31")).unwrap().len(),
        366
    );
    assert_eq!(s.query(&Query::hs300_stocks("2024-03-01")).unwrap().len(), 300);
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(
        s.stats().errors.iter().all(|e| e.contains("closed the connection")),
        "{:?}",
        s.stats().errors
    );

    server.fault(Fault::new("query_zz500_stocks", Action::Close).times(4));
    let error = s.query(&Query::zz500_stocks("2024-03-01")).unwrap_err();
    assert!(
        matches!(
            error,
            Error::Network {
                kind: NetworkKind::Disconnected,
                ..
            }
        ),
        "{error}"
    );
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_lost_session_logs_in_again() {
    let server = FakeServer::start();
    let config = Config {
        truce: Duration::ZERO, // every login elsewhere is long after the one before
        ..server.config()
    };
    let mut s = Session::open(config).unwrap();
    server.fault(Fault::new("query_zz500_stocks", Action::Kick));
    assert_eq!(s.query(&Query::zz500_stocks("2024-03-01")).unwrap().len(), 500);
    assert_eq!(s.stats().logins, 2);

    // Another client logs in with the same account: the server ends this session.
    let mut other = Connection::open(&server.address(), Duration::from_secs(2), &Pause::default()).unwrap();
    let login = encode_request(msg_type::LOGIN_REQUEST, "login\x01anonymous\x01123456\x010");
    other.exchange(&login).unwrap();
    assert_eq!(s.query(&Query::hs300_stocks("2024-03-01")).unwrap().len(), 300);
    assert_eq!(s.stats().logins, 3);
    assert!(
        s.stats().errors.iter().all(|e| e.contains("10001001")),
        "{:?}",
        s.stats().errors
    );

    server.fault(Fault::new("query_hs300_stocks", Action::Kick).times(4));
    let error = s.query(&Query::hs300_stocks("2024-03-01")).unwrap_err();
    assert!(matches!(error, Error::NotLoggedIn { .. }), "{error}");
    assert_eq!(error.code(), Some("10001001"));
}

#[test]
fn a_lost_page_starts_the_query_over() {
    let server = FakeServer::start();
    server.fault(Fault::new("query_stock_basic", Action::Kick).on_page(2));
    let mut s = session(&server);
    let mut told = Vec::new();
    let fetched = s.fetch(&Query::stock_basic(), &mut |rows| told.push(rows)).unwrap();
    assert_eq!(fetched.table.len(), 4000);
    assert_eq!(fetched.frames.len(), 3);
    assert_eq!(pages(&server, "query_stock_basic"), ["1", "2", "1", "2", "3"]);
    assert_eq!(told, [2000, 2000, 4000]);
    let mut codes: Vec<&str> = fetched.table.records().map(|r| r.get("code").unwrap()).collect();
    codes.dedup();
    assert_eq!(codes.len(), 4000);
}

#[test]
fn a_server_error_is_retried_on_the_same_connection() {
    let server = FakeServer::start();
    server.fault(Fault::new("query_adjust_factor", error("10005001", "系统级别错误")).times(3));
    let mut s = session(&server);
    let query = Query::adjust_factor("sh.600000", "1990-12-19", "2026-12-11");
    assert!(!s.query(&query).unwrap().is_empty());
    assert_eq!((s.stats().retries, s.stats().logins), (3, 1));
}

#[test]
fn a_request_baostock_does_not_take_is_not_sent_again() {
    let server = FakeServer::start();
    server.fault(Fault::new("query_adjust_factor", error("10004011", "无效的证券代码")));
    let mut s = session(&server);
    let query = Query::adjust_factor("sh.600000", "1990-12-19", "2026-12-11");
    let error = s.query(&query).unwrap_err();
    assert_eq!(
        error,
        Error::Server {
            method: "query_adjust_factor".into(),
            code: "10004011".into(),
            message: "无效的证券代码".into()
        }
    );
    assert_eq!(error.to_string(), "query_adjust_factor: 10004011 无效的证券代码");

    // An error in the query's own compressed reply type reads the same.
    let packed = Action::ErrorInReplyType {
        code: "10004012".into(),
        message: "无效的指标".into(),
    };
    server.fault(Fault::new("query_daily_history_k_AStock", packed));
    let error = s.query(&Query::daily_snapshot("2024-03-01")).unwrap_err();
    assert_eq!(error.code(), Some("10004012"));
    assert_eq!((s.stats().retries, s.stats().logins), (0, 1));
}

#[test]
fn crc32() {
    let server = FakeServer::start();
    // The server checks every request's CRC32 (and header and length); a wrong one is refused.
    let mut raw = Connection::open(&server.address(), Duration::from_secs(2), &Pause::default()).unwrap();
    let mut bad = encode_request(msg_type::LOGIN_REQUEST, "login\x01anonymous\x01123456\x010");
    let at = bad.len() - 2;
    bad[at] = if bad[at] == b'1' { b'2' } else { b'1' };
    let reply = raw.exchange(&bad).unwrap();
    let body = reply_body(&reply, Cut::DropLast).unwrap();
    assert!(body.starts_with(&format!("{MESSAGE_ERROR}\x01")), "{body:?}");

    // A refused CRC says that the request did not arrive as it was sent: sent again, it does.
    server.fault(Fault::new("query_trade_dates", Action::RejectCrc));
    let mut s = session(&server);
    s.query(&Query::trade_dates("2024-01-01", "2024-01-31")).unwrap();
    assert!(s.stats().errors[0].starts_with(&format!("query_trade_dates: {MESSAGE_ERROR}")));
    drop(s);
    // Every request this client sent passed the server's checks.
    let sent: Vec<_> = server.requests().into_iter().filter(|r| r.connection > 0).collect();
    assert!(
        sent.len() >= 4 && sent.iter().all(|r| !r.msg_type.is_empty()),
        "{sent:?}"
    );
}

fn error(code: &str, message: &str) -> Action {
    Action::Error {
        code: code.into(),
        message: message.into(),
    }
}

#[test]
fn a_refused_login_is_tried_again() {
    let server = FakeServer::start();
    server.fault(Fault::new("login", error("10002001", "网络接收错误")).times(3));
    let s = session(&server);
    assert_eq!((server.count("login"), s.stats().retries), (4, 3));
}

#[test]
fn a_login_refused_for_good_is_the_only_one() {
    for (code, trouble) in [
        ("10001011", Trouble::Blocked),
        ("10001004", Trouble::Outdated),
        ("10001002", Trouble::LoginRefused),
        ("10001005", Trouble::LoginFull),
    ] {
        let server = FakeServer::start();
        server.fault(Fault::all_from(1, error(code, "")));
        let error = Session::open(server.config()).unwrap_err();
        assert_eq!((error.trouble(), error.code()), (Some(trouble), Some(code)));
        assert_eq!(server.requests().len(), 1, "{code}");
    }
}

#[test]
fn a_server_that_blocked_this_computer_hears_nothing_more() {
    let server = FakeServer::start();
    let mut s = session(&server);
    server.fault(Fault::all_from(3, error("10001011", "黑名单用户")));
    s.query(&Query::hs300_stocks("2024-03-01")).unwrap();
    let error = s.query(&Query::zz500_stocks("2024-03-01")).unwrap_err();
    assert_eq!(error.trouble(), Some(Trouble::Blocked));
    drop(s);
    assert_eq!(server.requests().len(), 3, "a login and two queries, no logout");
}

/// After a timeout or a reply that does not read the connection may still be open at the other end.
#[test]
fn a_new_connection_comes_after_the_old_one_was_logged_out_and_closed() {
    let server = FakeServer::start();
    server.fault(Fault::new("query_trade_dates", Action::CorruptZlib));
    server.fault(Fault::new("query_hs300_stocks", Action::Stall));
    let config = Config {
        timeout: Duration::from_millis(300),
        ..server.config()
    };
    let mut s = Session::open(config).unwrap();
    s.query(&Query::trade_dates("2024-01-01", "2024-01-31")).unwrap();
    s.query(&Query::hs300_stocks("2024-03-01")).unwrap();
    assert_eq!((server.connections(), server.most_open()), (3, 1));
    let methods: Vec<String> = server.requests().iter().map(|r| r.method().to_string()).collect();
    let days = "query_trade_dates";
    let expected = [
        "login",
        days,
        "logout",
        "login",
        days,
        "query_hs300_stocks",
        "login",
        "query_hs300_stocks",
    ];
    assert_eq!(methods, expected, "a logout after the stall was not read");
}

#[test]
fn no_more_requests_are_sent_a_day_than_the_limit() {
    let server = FakeServer::start();
    let config = Config {
        limits: Limits {
            requests: 3,
            ..Limits::none()
        },
        ledger: Ledger::default(),
        ..server.config()
    };
    let mut s = Session::open(config.clone()).unwrap();
    let members = Query::hs300_stocks("2024-03-01");
    (0..2).for_each(|_| drop(s.query(&members).unwrap()));
    assert_eq!(s.query(&members).unwrap_err(), Error::DayLimit);
    drop(s);
    assert_eq!(config.ledger.today(), 4, "a login, two queries and the logout");
    assert_eq!(Session::open(config).unwrap_err(), Error::DayLimit);
    assert_eq!(server.connections(), 1);
}

#[test]
fn logins_keep_apart_and_are_not_too_many() {
    let server = FakeServer::start();
    let config = Config {
        limits: Limits {
            between_logins: Duration::from_millis(200),
            logins: (3, Duration::from_secs(60)),
            ..Limits::none()
        },
        ledger: Ledger::default(),
        ..server.config()
    };
    let started = Instant::now();
    (0..3).for_each(|_| drop(Session::open(config.clone()).unwrap()));
    assert!(started.elapsed() >= Duration::from_millis(400));
    let error = Session::open(config).unwrap_err();
    assert_eq!(error.trouble(), Some(Trouble::ManyLogins), "{error}");
    assert_eq!(server.count("login"), 3);
}

/// Another program that logs in whenever its session is over, as Python's update does; it ends with the server.
fn rival(server: &FakeServer) -> thread::JoinHandle<()> {
    let address = server.address();
    let log_in = encode_request(msg_type::LOGIN_REQUEST, "login\x01anonymous\x01123456\x010");
    let days = Query::trade_dates("2024-01-01", "2024-01-31");
    let ask = encode_request(msg_type::TRADE_DATES_REQUEST, &days.body("anonymous", 1));
    let mut other = Connection::open(&address, Duration::from_secs(2), &Pause::default()).unwrap();
    other.exchange(&log_in).unwrap();
    thread::spawn(move || {
        while let Ok(reply) = other.exchange(&ask) {
            let kicked = reply_body(&reply, Cut::DropLast).unwrap().starts_with("10001001");
            if kicked && other.exchange(&log_in).is_err() {
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
    })
}

#[test]
fn two_programs_do_not_end_each_others_session_for_ever() {
    let server = FakeServer::start();
    let mut s = session(&server);
    let other = rival(&server);
    let mut ask = || loop {
        thread::sleep(Duration::from_millis(20)); // time for the other to log in again
        if let Err(error) = s.query(&Query::trade_dates("2024-01-01", "2024-01-31")) {
            return error;
        }
    };
    assert_eq!(ask(), Error::TakenOver);
    assert_eq!(s.stats().logins, 2, "one login, and one more after the first loss");
    drop((s, server));
    other.join().unwrap();
}

/// A config for the server whose waits, a minute long, end once the sender is dropped.
fn stoppable(server: &FakeServer) -> (Config, mpsc::Sender<()>) {
    let (going, stopped) = mpsc::channel::<()>();
    let stopped = Mutex::new(stopped);
    let config = Config {
        timeout: Duration::from_secs(60),
        waits: vec![Duration::from_secs(60)],
        pause: Pause::new(move |time| stopped.lock().unwrap().recv_timeout(time) == Err(RecvTimeoutError::Timeout)),
        ..server.config()
    };
    (config, going)
}

#[test]
fn a_session_stops_in_the_middle_of_any_wait() {
    let calendar = Query::trade_dates("2024-01-01", "2024-01-31");
    let waits = [
        ("for a reply", Fault::new("query_trade_dates", Action::Stall)),
        ("for the next try", Fault::new("query_trade_dates", Action::Close)),
    ];
    for (wait, fault) in waits {
        let server = FakeServer::start();
        let (config, going) = stoppable(&server);
        let mut s = Session::open(config).unwrap();
        server.fault(fault);
        let started = Instant::now();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            drop(going);
        });
        assert_eq!(s.query(&calendar).unwrap_err(), Error::Stopped, "{wait}");
        drop(s);
        assert!(started.elapsed() < Duration::from_secs(10), "{wait}");
        assert_eq!(server.count("logout"), 0, "{wait}: the connection just closes");
    }
}

#[test]
fn a_session_stops_while_it_opens() {
    let server = FakeServer::start();
    server.fault(Fault::new("login", Action::Stall));
    let (config, going) = stoppable(&server);
    drop(going);
    assert_eq!(Session::open(config).unwrap_err(), Error::Stopped);
}

#[test]
fn dropping_a_session_logs_out() {
    let server = FakeServer::start();
    let s = session(&server);
    drop(s);
    let last = server.requests().pop().unwrap();
    assert_eq!(last.msg_type, msg_type::LOGOUT_REQUEST);
    assert_eq!(last.fields[0], "logout");
    assert_eq!(last.fields[2].len(), 14);
    let s = session(&server);
    s.logout().unwrap();
    assert_eq!(server.count("logout"), 2);
}

#[test]
fn one_session_per_process() {
    let server = FakeServer::start();
    let first = session(&server);
    let (tx, rx) = mpsc::channel();
    let config = server.config();
    let waiter = thread::spawn(move || {
        assert_eq!(Session::try_open(config.clone()).unwrap_err(), Error::Busy);
        tx.send("refused").unwrap();
        let second = Session::open(config).unwrap();
        tx.send("opened").unwrap();
        drop(second);
    });
    assert_eq!(rx.recv().unwrap(), "refused");
    assert!(
        rx.recv_timeout(Duration::from_millis(200)).is_err(),
        "a second session opened beside the first"
    );
    drop(first);
    assert_eq!(rx.recv_timeout(Duration::from_secs(60)).unwrap(), "opened");
    waiter.join().unwrap();
}

#[test]
fn invalid_requests_are_not_sent() {
    let server = FakeServer::start();
    let mut s = session(&server);
    let error = s
        .query(&Query::daily_bars(
            "600000.SH",
            HISTORY_FIELDS,
            "2024-01-01",
            "2024-12-31",
        ))
        .unwrap_err();
    assert!(matches!(error, Error::InvalidRequest(_)), "{error}");
    assert_eq!(server.count("query_history_k_data_plus"), 0);
    let bad_key = Config {
        api_key: Some("bs-123".into()),
        ..server.config()
    };
    assert!(matches!(Session::open(bad_key), Err(Error::InvalidApiKey(_))));
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("wq-source-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn the_cache_answers_a_request_it_has() {
    let server = FakeServer::start();
    let dir = temp_dir("cache");
    let cache = RawCache::in_data_dir(&dir);
    let mut s = session(&server);
    let query = Query::daily_bars("sh.600000", HISTORY_FIELDS, "2010-01-01", "2021-12-31");
    let mut told = Vec::new();
    let mut fetch = |query: &Query, options| {
        cache
            .fetch(&mut s, query, options, &mut |rows| told.push(rows))
            .unwrap()
    };
    let fetched = fetch(&query, FetchOptions::default());
    assert_eq!(server.count("query_history_k_data_plus"), 2);
    let path = cache.path(&query);
    assert!(path.starts_with(dir.join("raw").join("baostock").join("history").join("sh.600000")));
    // Asked again: from the file, no request.
    assert_eq!(fetch(&query, FetchOptions::default()), fetched);
    assert_eq!(cache.get(&query).unwrap().unwrap(), fetched);
    assert_eq!(server.count("query_history_k_data_plus"), 2);
    // Refreshed: asked again and rewritten.
    let refresh = FetchOptions {
        refresh: true,
        ..FetchOptions::default()
    };
    assert_eq!(fetch(&query, refresh), fetched);
    assert_eq!(server.count("query_history_k_data_plus"), 4);
    // The file keeps the replies as received, compressed pages and all.
    let entry = cache.read(&path).unwrap().unwrap();
    assert_eq!(entry.frames.len(), 2);
    assert_eq!(entry.query().unwrap(), query);
    assert_eq!(entry.client_version, "00.9.40");

    // An empty answer is not kept unless asked; a later day is asked again.
    let later = Query::daily_snapshot("2026-12-14");
    assert!(fetch(&later, FetchOptions::default()).is_empty());
    assert!(!cache.path(&later).exists());
    let keep = FetchOptions {
        keep_empty: true,
        ..FetchOptions::default()
    };
    assert!(fetch(&later, keep).is_empty());
    assert!(cache.path(&later).exists());

    // No temporary file is left behind.
    let mut leftovers = Vec::new();
    let mut stack = vec![dir.clone()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(d).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "tmp") {
                leftovers.push(path);
            }
        }
    }
    assert!(leftovers.is_empty(), "{leftovers:?}");

    // A file that is not what it should be is no answer: BaoStock is asked again, and the file written anew.
    std::fs::write(&path, b"garbage").unwrap();
    assert!(matches!(cache.get(&query), Err(Error::Cache { .. })));
    assert_eq!(fetch(&query, FetchOptions::default()), fetched);
    assert_eq!(cache.get(&query).unwrap().unwrap(), fetched);
    // The pages of its three answers from BaoStock were told, none for the file's.
    assert_eq!(told, [2000, fetched.len()].repeat(3));
    let other = Query::daily_bars("sh.600000", "date,code", "2010-01-01", "2021-12-31");
    std::fs::copy(cache.path(&later), cache.path(&other)).unwrap();
    assert!(matches!(cache.get(&other), Err(Error::Cache { .. })));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The parts of the way gone, and what is wrong with the last one.
fn way(config: Config) -> (Vec<Part>, Option<Trouble>) {
    let steps = check(config, "2026-01-05").unwrap();
    let (last, before) = steps.split_last().unwrap();
    assert!(before.iter().all(|step| step.error.is_none()), "{steps:?}");
    let trouble = last.error.as_ref().map(|error| error.trouble().unwrap());
    (steps.iter().map(|step| step.part).collect(), trouble)
}

#[test]
fn the_way_to_baostock_is_gone_once_as_far_as_it_leads() {
    let all = [Part::Name, Part::Port, Part::Login, Part::Request];
    let days = "query_trade_dates";
    for (method, action, parts, trouble, sent) in [
        ("login", None, 4, None, 3),
        (
            "login",
            Some(error("10001011", "黑名单用户")),
            3,
            Some(Trouble::Blocked),
            1,
        ),
        ("login", Some(error("10001005", "")), 3, Some(Trouble::LoginFull), 1),
        ("login", Some(Action::Close), 3, Some(Trouble::NoAnswer), 1),
        (days, Some(error("10005001", "")), 4, Some(Trouble::ServerError), 3),
        (days, Some(Action::CorruptZlib), 4, Some(Trouble::Garbled), 3),
        (days, Some(Action::Kick), 4, Some(Trouble::TakenOver), 2),
    ] {
        let server = FakeServer::start();
        if let Some(action) = action {
            server.fault(Fault::new(method, action));
        }
        assert_eq!(way(server.config()), (all[..parts].to_vec(), trouble));
        assert_eq!(
            (server.requests().len(), server.connections()),
            (sent, 1),
            "{trouble:?}"
        );
    }
}

#[test]
fn the_way_ends_where_no_one_takes_the_connection_and_where_no_login_may_be_sent() {
    let closed = FakeServer::start().config(); // the server is gone by now
    assert_eq!(way(closed), (vec![Part::Name, Part::Port], Some(Trouble::NoConnection)));
    let server = FakeServer::start();
    let config = Config {
        limits: Limits {
            requests: 0,
            ..Limits::none()
        },
        ..server.config()
    };
    let to_login = vec![Part::Name, Part::Port, Part::Login];
    assert_eq!(way(config), (to_login, Some(Trouble::DayLimit)));
    assert_eq!(server.requests().len(), 0);
}
