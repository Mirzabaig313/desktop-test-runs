//! The command line: `--rows <n> --run <scenario> --table <virtual|all>`.

/// What the app does by itself between `begin` and `end`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scenario {
    Rest,
    Scroll,
    Sort,
    Search,
    Live,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Table {
    /// Only the rows near the window are built.
    Virtual,
    /// Every row is built.
    All,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    pub rows: usize,
    pub table: Table,
    /// Without one the app stays open, for a person to use.
    pub run: Option<Scenario>,
}

impl Options {
    /// A wrong option ends the program with code 2.
    pub fn from_command_line() -> Options {
        Options::parse(std::env::args().skip(1)).unwrap_or_else(|problem| {
            eprintln!("{problem}");
            std::process::exit(2)
        })
    }

    pub fn parse(mut words: impl Iterator<Item = String>) -> Result<Options, String> {
        let mut options = Options {
            rows: 1_000,
            table: Table::Virtual,
            run: None,
        };
        while let Some(name) = words.next() {
            let value = words.next().ok_or(format!("{name} needs a value"))?;
            let wrong = || format!("{name} cannot be {value}");
            match name.as_str() {
                "--rows" => options.rows = value.parse().map_err(|_| wrong())?,
                "--table" => options.table = table(&value).ok_or_else(wrong)?,
                "--run" => options.run = Some(scenario(&value).ok_or_else(wrong)?),
                _ => return Err(format!("there is no option {name}")),
            }
        }
        Ok(options)
    }
}

fn table(word: &str) -> Option<Table> {
    match word {
        "virtual" => Some(Table::Virtual),
        "all" => Some(Table::All),
        _ => None,
    }
}

fn scenario(word: &str) -> Option<Scenario> {
    match word {
        "rest" => Some(Scenario::Rest),
        "scroll" => Some(Scenario::Scroll),
        "sort" => Some(Scenario::Sort),
        "search" => Some(Scenario::Search),
        "live" => Some(Scenario::Live),
        _ => None,
    }
}
