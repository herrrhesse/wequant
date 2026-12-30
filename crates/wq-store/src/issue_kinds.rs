//! The data_issues kinds: the table each is recorded in, whether it is a state, the class of data it taints in its
//! (code, date) cell as an anomaly, and its level. wequant's kinds are wequant.data.schema.ISSUE_KINDS (a test compares
//! the two); the App's own are those only its merge records. Candidacy judges by the levels, the panel excludes
//! anomalous days by the classes, and labels names both.

/// Of the classes and levels of the kinds, and of what leaving out a level does (wequant.data.schema
/// ANOMALY_VERSION): bumped when one of them changes meaning.
pub const ANOMALY_VERSION: i64 = 1;

/// How much an issue kind taints the data it marks (wequant.data.schema ISSUE_KINDS: an anomaly's level).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IssueLevel {
    /// The data contradicted the exchange's and was corrected or dropped by an approved, evidenced resolution.
    Error,
    Suspicious,
    Notice,
    /// Not an anomaly: no cell a run reads is affected.
    None,
}

impl IssueLevel {
    /// Its name as wequant writes levels (error, suspicious, notice); None for IssueLevel::None.
    pub fn name(self) -> Option<&'static str> {
        match self {
            IssueLevel::Error => Some("error"),
            IssueLevel::Suspicious => Some("suspicious"),
            IssueLevel::Notice => Some("notice"),
            IssueLevel::None => None,
        }
    }
}

/// The anomaly levels, most severe first (wequant.data.schema LEVELS).
pub const LEVELS: [&str; 3] = ["error", "suspicious", "notice"];

/// The actions of rows that mark no anomaly, whatever their kind (wequant.data.schema NOT_ANOMALOUS_ACTIONS).
pub const NOT_ANOMALOUS_ACTIONS: &[&str] = &[
    "security_removed",
    "span_dropped",
    "duplicate_dropped",
    "status_dropped",
];

/// What an anomaly taints in its cell (wequant.data.schema CLASSES).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anomaly {
    /// open, high, low, close, preclose, their adjusted values and the limits derived from the preclose.
    Price,
    Volume,
    Bar,
    Gap,
    Limits,
    Status,
    Adjustment,
}

impl Anomaly {
    /// Its name as wequant writes classes.
    pub fn name(self) -> &'static str {
        match self {
            Anomaly::Price => "price",
            Anomaly::Volume => "volume",
            Anomaly::Bar => "bar",
            Anomaly::Gap => "gap",
            Anomaly::Limits => "limits",
            Anomaly::Status => "status",
            Anomaly::Adjustment => "adjustment",
        }
    }
}

/// One data_issues kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IssueKind {
    pub kind: &'static str,
    /// The table its rows name.
    pub table: &'static str,
    /// Replaced by its writer on every run, rather than kept as a record.
    pub state: bool,
    /// The class of data it taints in its cell; None when it is no anomaly.
    pub anomaly: Option<Anomaly>,
    pub level: IssueLevel,
}

const fn kind(
    kind: &'static str,
    table: &'static str,
    state: bool,
    anomaly: Option<Anomaly>,
    level: IssueLevel,
) -> IssueKind {
    IssueKind {
        kind,
        table,
        state,
        anomaly,
        level,
    }
}

use Anomaly as A;
use IssueLevel as L;

/// wequant's kinds, in wequant.data.schema.ISSUE_KINDS' order.
#[rustfmt::skip]
pub const ISSUE_KINDS: &[IssueKind] = &[
    kind("own_row_dropped", "bars", false, Some(A::Gap), L::Suspicious),
    kind("own_price_order", "bars", false, Some(A::Price), L::Error),
    kind("off_scale", "bars", false, Some(A::Gap), L::Suspicious),
    kind("removed_security", "bars", false, None, L::None),
    kind("adj_blip", "adj_factor", false, Some(A::Adjustment), L::Suspicious),
    kind("invalid_member_code", "index_members", false, None, L::None),
    kind("bar_added", "bars", false, Some(A::Bar), L::Notice),
    kind("bar_unconfirmed", "bars", false, Some(A::Gap), L::Suspicious),
    kind("duplicate_code", "bars", false, None, L::None),
    kind("price_mismatch", "bars", false, Some(A::Price), L::Error),
    kind("average_price", "bars", false, Some(A::Volume), L::Error),
    kind("amount_carried", "bars", false, Some(A::Volume), L::Error),
    kind("stale_volume", "bars", false, Some(A::Status), L::Error),
    kind("volume_truncated", "bars", false, Some(A::Volume), L::Error),
    kind("preclose_odd", "bars", false, Some(A::Price), L::Error),
    kind("price_noted", "bars", false, Some(A::Price), L::Notice),
    kind("price_unverified", "bars", false, Some(A::Price), L::Suspicious),
    kind("volume_noted", "bars", false, Some(A::Volume), L::Notice),
    kind("volume_unverified", "bars", false, Some(A::Volume), L::Suspicious),
    kind("close_preclose_off", "bars", true, Some(A::Price), L::Suspicious),
    kind("snapshot_truncated", "bars", true, Some(A::Volume), L::Suspicious),
    kind("volume_mismatch", "bars", false, Some(A::Volume), L::Suspicious),
    kind("amount_mismatch", "bars", false, Some(A::Volume), L::Suspicious),
    kind("preclose_mismatch", "bars", false, Some(A::Price), L::Suspicious),
    kind("tradestatus_conflict", "daily_status", false, Some(A::Status), L::Suspicious),
    kind("before_first_bar", "daily_status", false, None, L::None),
    kind("event_unconfirmed", "adj_factor", false, Some(A::Adjustment), L::Suspicious),
    kind("event_added", "adj_factor", false, Some(A::Adjustment), L::Notice),
    kind("step_mismatch", "adj_factor", false, Some(A::Adjustment), L::Suspicious),
    kind("event_missing", "adj_factor", true, Some(A::Adjustment), L::Suspicious),
    kind("event_unimplied", "adj_factor", true, Some(A::Adjustment), L::Suspicious),
    kind("event_step_off", "adj_factor", true, Some(A::Adjustment), L::Suspicious),
    kind("no_bars", "securities", false, None, L::None),
    kind("limit_breach", "bars", true, Some(A::Limits), L::Notice),
];

/// The kinds only the App's merge records (wq-data's merge::flags), none of them wequant's, in the order of
/// docs/app-format.md's level table: each with the class and level of the wequant kind nearest in meaning
/// (docs/app-format.md, "data_issues 的级别"). Never a state: each row records what one merge did.
#[rustfmt::skip]
pub const APP_ISSUE_KINDS: &[IssueKind] = &[
    kind("price_order", "bars", false, Some(A::Price), L::Error),
    kind("price_differs", "bars", false, Some(A::Price), L::Suspicious),
    kind("volume_differs", "bars", false, Some(A::Volume), L::Suspicious),
    kind("amount_differs", "bars", false, Some(A::Volume), L::Suspicious),
    kind("source_differs", "bars", false, Some(A::Price), L::Suspicious),
    kind("row_malformed", "bars", false, Some(A::Gap), L::Suspicious),
    kind("price_missing", "bars", false, Some(A::Gap), L::Suspicious),
    kind("outside_span", "bars", false, Some(A::Gap), L::Suspicious),
    kind("duplicate_row", "bars", false, Some(A::Gap), L::Suspicious),
    kind("status_malformed", "daily_status", false, Some(A::Status), L::Suspicious),
    kind("index_row_malformed", "index_bars", false, Some(A::Gap), L::Suspicious),
    kind("members_unusable", "index_members", false, None, L::Suspicious),
    kind("member_count_off", "index_members", false, None, L::Suspicious),
    kind("basic_malformed", "securities", false, None, L::Notice),
    kind("factor_unusable", "adj_factor", false, Some(A::Adjustment), L::Notice),
    kind("code_malformed", "bars", false, None, L::None),
    kind("turn_malformed", "bars", false, None, L::None),
    kind("own_not_joined", "bars", false, None, L::None),
];

/// A kind, wequant's or the App's; None for one this WeQuant does not know.
pub fn issue_kind(kind: &str) -> Option<&'static IssueKind> {
    ISSUE_KINDS.iter().chain(APP_ISSUE_KINDS).find(|k| k.kind == kind)
}

/// The level of a kind, wequant's or the App's; None for one this WeQuant does not know.
pub fn issue_level(kind: &str) -> Option<IssueLevel> {
    issue_kind(kind).map(|k| k.level)
}
