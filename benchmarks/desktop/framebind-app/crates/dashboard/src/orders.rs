//! The orders and the bars, worked out from a row's number as SPEC.md says.

const FIRST: [&str; 16] = [
    "Ada", "Ben", "Cleo", "Dan", "Eva", "Finn", "Gita", "Hugo", "Ines", "Jon", "Kira", "Leo",
    "Mona", "Nils", "Olga", "Paul",
];
const LAST: [&str; 16] = [
    "Adler", "Berg", "Costa", "Dahl", "Evans", "Fuchs", "Grant", "Holm", "Ito", "Jansen", "Klein",
    "Lopez", "Meyer", "Novak", "Okoye", "Price",
];
const CITY: [&str; 12] = [
    "Berlin", "Porto", "Oslo", "Lima", "Kyoto", "Cairo", "Quito", "Turin", "Ghent", "Perth",
    "Accra", "Malmo",
];
const STATUS: [&str; 4] = ["Paid", "Open", "Sent", "Refunded"];

/// How many bars the chart has.
pub const BARS: usize = 24;

#[derive(Clone, Debug, PartialEq)]
pub struct Order {
    pub id: u64,
    pub customer: String,
    pub city: &'static str,
    pub status: &'static str,
    pub cents: u64,
}

pub fn all_orders(count: usize) -> Vec<Order> {
    (0..count as u64).map(order).collect()
}

fn order(index: u64) -> Order {
    let h = hash(index);
    Order {
        id: 100_000 + index,
        customer: format!("{} {}", pick(&FIRST, h), pick(&LAST, h / 16)),
        city: pick(&CITY, h / 256),
        status: pick(&STATUS, h / 4096),
        cents: 500 + (h / 65_536) % 50_000,
    }
}

fn hash(index: u64) -> u64 {
    (index + 1).wrapping_mul(2_654_435_761) % (1 << 32)
}

/// Word `n`, counted round and round.
fn pick(words: &[&'static str], n: u64) -> &'static str {
    words[n as usize % words.len()]
}

/// The bars at the start.
pub fn chart_bars() -> [u64; BARS] {
    std::array::from_fn(|bar| bar_percent(bar as u64))
}

/// A bar in percent of the chart's height.
pub fn bar_percent(bar: u64) -> u64 {
    20 + hash(bar) % 80
}

/// The places in `orders` of the rows to show: those whose customer or city holds `query`, in
/// capitals or not, by id or by amount.
pub fn shown_orders(orders: &[Order], query: &str, by_amount: bool) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    let holds = |text: &str| text.to_lowercase().contains(&query);
    let mut shown: Vec<usize> = (0..orders.len())
        .filter(|&i| query.is_empty() || holds(&orders[i].customer) || holds(orders[i].city))
        .collect();
    if by_amount {
        shown.sort_by_key(|&i| orders[i].cents);
    }
    shown
}

/// Cents as `$1,234.56`.
pub fn money(cents: u64) -> String {
    format!("${}.{:02}", grouped(cents / 100), cents % 100)
}

/// A number as `1,234,567`.
pub fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (place, digit) in digits.chars().enumerate() {
        if place > 0 && (digits.len() - place).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}
