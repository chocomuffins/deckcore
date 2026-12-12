use std::fmt;

#[derive(Debug)]
pub enum Error {
    NotImplemented(&'static str),
    OutOfRange {
        what: &'static str,
        value: u32,
        min: u32,
        max: u32,
    },
    Io(std::io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotImplemented(what) => write!(f, "{what} is not implemented yet"),
            Error::OutOfRange {
                what,
                value,
                min,
                max,
            } => {
                write!(f, "{what} {value} is outside {min}..={max}")
            }
            Error::Io(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(err: std::io::Error) -> Self {
        Error::Io(err)
    }
}
