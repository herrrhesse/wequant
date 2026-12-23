//! A small market with the fields an account reads, built from hand-written grids or a fixture's
//! (tests/account/fake.py's FakePanel).

use serde_json::Value as Json;
use wq_core::account::Market;
use wq_core::panel::Delisted;
use wq_rules::{Board, Exchange};
use wq_store::Matrix;
use wq_store::date::parse_iso;

/// The grids of a market, day × stock: open = close = the prices, traded where there is one, factors 1, no limits and
/// no delistings unless given.
pub struct Grids {
    pub dates: Vec<i32>,
    pub boards: Vec<Board>,
    pub exchanges: Vec<Exchange>,
    pub traded: Matrix<bool>,
    pub open: Matrix<f64>,
    pub close: Matrix<f64>,
    pub amount: Matrix<f64>,
    pub factor: Matrix<f64>,
    pub limit_up: Matrix<f64>,
    pub limit_down: Matrix<f64>,
    pub delistings: Vec<Delisted>,
}

/// A grid from its rows, one per day.
pub fn grid<R: AsRef<[f64]>>(rows: &[R]) -> Matrix<f64> {
    let cols = rows[0].as_ref().len();
    by_day(
        rows.len(),
        cols,
        &rows.iter().flat_map(|row| row.as_ref()).copied().collect::<Vec<f64>>(),
    )
}

/// A grid from its cells day by day.
fn by_day<T: Copy + Send>(rows: usize, cols: usize, cells: &[T]) -> Matrix<T> {
    assert_eq!(cells.len(), rows * cols);
    let columns = (0..cols).flat_map(|col| (0..rows).map(move |row| cells[row * cols + col]));
    Matrix::new(rows, cols, columns.collect())
}

impl Grids {
    /// Stocks of one board; their exchanges are their codes' suffixes.
    pub fn new<R: AsRef<[f64]>>(dates: &[&str], codes: &[&str], board: &str, prices: &[R]) -> Grids {
        let prices = grid(prices);
        assert_eq!((prices.rows(), prices.cols()), (dates.len(), codes.len()));
        let traded = prices.map(f64::is_finite);
        let free = |sign: f64| traded.map(move |traded| if traded { sign * f64::INFINITY } else { f64::NAN });
        Grids {
            dates: dates.iter().map(|day| parse_iso(day).unwrap()).collect(),
            boards: vec![Board::parse(board).unwrap(); codes.len()],
            exchanges: codes.iter().map(|code| Exchange::parse(&code[7..]).unwrap()).collect(),
            limit_up: free(1.0),
            limit_down: free(-1.0),
            traded,
            open: prices.clone(),
            close: prices.clone(),
            amount: prices.map(|_| f64::NAN),
            factor: prices.map(|_| 1.0),
            delistings: Vec::new(),
        }
    }

    pub fn close<R: AsRef<[f64]>>(mut self, rows: &[R]) -> Grids {
        self.close = grid(rows);
        self
    }

    pub fn factor<R: AsRef<[f64]>>(mut self, rows: &[R]) -> Grids {
        self.factor = grid(rows);
        self
    }

    pub fn limits<R: AsRef<[f64]>>(mut self, up: &[R], down: &[R]) -> Grids {
        (self.limit_up, self.limit_down) = (grid(up), grid(down));
        self
    }

    pub fn board(mut self, col: usize, board: &str) -> Grids {
        self.boards[col] = Board::parse(board).unwrap();
        self
    }

    /// The stock of col leaves the market, handled at the open of day.
    pub fn left(&mut self, col: usize, day: &str, kind: &str, approximate: bool) {
        self.delistings.push(Delisted {
            col,
            day: parse_iso(day),
            approximate,
            last_bar: None,
            kind: kind.into(),
        });
    }

    /// A market of tools/diff/account_fixtures.py (_grids).
    pub fn read(found: &Json) -> Grids {
        let items = |name: &str| found[name].as_array().unwrap();
        let texts = |name: &str| items(name).iter().map(|text| text.as_str().unwrap());
        let dates: Vec<i32> = items("dates").iter().map(day).collect();
        let boards: Vec<Board> = texts("boards").map(|name| Board::parse(name).unwrap()).collect();
        let (rows, cols) = (dates.len(), boards.len());
        let grid = |name: &str| {
            let cells = items(name).iter().map(|bits| f64::from_bits(bits.as_u64().unwrap()));
            by_day(rows, cols, &cells.collect::<Vec<f64>>())
        };
        let traded: Vec<bool> = items("traded").iter().map(|cell| cell.as_bool().unwrap()).collect();
        Grids {
            exchanges: texts("exchanges").map(|name| Exchange::parse(name).unwrap()).collect(),
            traded: by_day(rows, cols, &traded),
            open: grid("open"),
            close: grid("close"),
            amount: grid("amount"),
            factor: grid("factor"),
            limit_up: grid("limit_up"),
            limit_down: grid("limit_down"),
            delistings: items("delistings").iter().map(delisted).collect(),
            dates,
            boards,
        }
    }

    pub fn market(&self) -> Market<'_> {
        Market {
            dates: &self.dates,
            boards: self.boards.clone(),
            exchanges: self.exchanges.clone(),
            traded: &self.traded,
            open: &self.open,
            close: &self.close,
            amount: &self.amount,
            factor: &self.factor,
            limit_up: &self.limit_up,
            limit_down: &self.limit_down,
            delistings: self.delistings.clone(),
        }
    }
}

fn day(found: &Json) -> i32 {
    i32::try_from(found.as_i64().unwrap()).unwrap()
}

/// [column, day, approximate, kind].
fn delisted(found: &Json) -> Delisted {
    Delisted {
        col: usize::try_from(found[0].as_u64().unwrap()).unwrap(),
        day: (!found[1].is_null()).then(|| day(&found[1])),
        approximate: found[2].as_bool().unwrap(),
        last_bar: None,
        kind: found[3].as_str().unwrap().into(),
    }
}
