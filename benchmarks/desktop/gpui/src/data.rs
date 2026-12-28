//! The dashboard's data, worked out from the row's number alone (SPEC.md, "The data").

use gpui::SharedString;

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
pub const BARS: usize = 24;

pub struct Order {
    pub id: SharedString,
    pub customer: SharedString,
    pub city: &'static str,
    pub status: &'static str,
    pub cents: u64,
}

fn hash(i: u64) -> u64 {
    i.wrapping_add(1).wrapping_mul(2_654_435_761) % (1 << 32)
}

impl Order {
    pub fn new(i: usize) -> Self {
        let h = hash(i as u64);
        let pick = |divisor: u64, len: usize| (h / divisor) as usize % len;
        Self {
            id: format!("#{}", 100_000 + i).into(),
            customer: format!("{} {}", FIRST[pick(1, 16)], LAST[pick(16, 16)]).into(),
            city: CITY[pick(256, 12)],
            status: STATUS[pick(4_096, 4)],
            cents: 500 + (h / 65_536) % 50_000,
        }
    }

    fn matches(&self, query: &str) -> bool {
        contains_ignoring_case(&self.customer, query) || contains_ignoring_case(self.city, query)
    }
}

fn contains_ignoring_case(text: &str, query: &str) -> bool {
    query.is_empty()
        || text
            .as_bytes()
            .windows(query.len())
            .any(|part| part.eq_ignore_ascii_case(query.as_bytes()))
}

pub fn orders(count: usize) -> Vec<Order> {
    (0..count).map(Order::new).collect()
}

/// The height of bar `b`, in percent.
fn bar(b: usize) -> u64 {
    20 + hash(b as u64) % 80
}

pub fn bars() -> [u64; BARS] {
    std::array::from_fn(bar)
}

fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

pub fn dollars(cents: u64) -> String {
    format!("${}.{:02}", thousands(cents / 100), cents % 100)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sort {
    Id,
    Amount,
}

impl Sort {
    pub fn toggled(self) -> Self {
        match self {
            Self::Id => Self::Amount,
            Self::Amount => Self::Id,
        }
    }
}

/// Which orders the table shows, in order: their places in `orders`.
pub fn visible(orders: &[Order], query: &str, sort: Sort) -> Vec<usize> {
    let mut shown: Vec<usize> = (0..orders.len()).filter(|&i| orders[i].matches(query)).collect();
    if sort == Sort::Amount {
        shown.sort_by_key(|&i| orders[i].cents);
    }
    shown
}

/// The numbers on the four cards.
pub struct Figures {
    orders: u64,
    revenue_cents: u64,
    customers: u64,
    refunds: u64,
}

impl Figures {
    pub fn of(orders: &[Order]) -> Self {
        Self {
            orders: orders.len() as u64,
            revenue_cents: orders.iter().map(|o| o.cents).sum(),
            // There are 256 pairs of names, and the first 256 rows have one each.
            customers: orders.len().min(256) as u64,
            refunds: orders.iter().filter(|o| o.status == "Refunded").count() as u64,
        }
    }

    /// Tick `t` of the live scenario: every number changes.
    pub fn tick(&mut self, t: u32) {
        self.orders += 1;
        self.revenue_cents += Order::new(t as usize).cents;
        self.customers += 1;
        self.refunds += 1;
    }

    pub fn cards(&self) -> [(&'static str, String); 4] {
        [
            ("Orders", thousands(self.orders)),
            ("Revenue", dollars(self.revenue_cents)),
            ("Customers", thousands(self.customers)),
            ("Refunds", thousands(self.refunds)),
        ]
    }
}

/// Tick `t` of the live scenario: one bar changes.
pub fn tick_bar(bars: &mut [u64; BARS], t: u32) {
    let t = t as usize;
    bars[t % BARS] = bar(BARS + t);
}

#[cfg(test)]
mod tests;
