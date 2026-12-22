use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Parity {
    None,
    Even,
    Odd,
}

impl Parity {
    pub const NAMES: &'static str = "none, even, or odd";

    #[must_use]
    pub fn parse(name: &str) -> Option<Parity> {
        [Parity::None, Parity::Even, Parity::Odd].into_iter().find(|p| p.name() == name)
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Parity::None => "none",
            Parity::Even => "even",
            Parity::Odd => "odd",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SerialLine {
    pub path: String,
    pub baud: u32,
    pub parity: Parity,
    pub stop_bits: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    Tcp { host: String, port: u16 },
    RtuOverTcp { host: String, port: u16 },
    Serial(SerialLine),
}

impl fmt::Display for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Link::Tcp { host, port } => write!(f, "{host}:{port}"),
            Link::RtuOverTcp { host, port } => write!(f, "{host}:{port} (RTU over TCP)"),
            Link::Serial(SerialLine { path, baud, parity, stop_bits }) => {
                let parity = match parity {
                    Parity::None => 'N',
                    Parity::Even => 'E',
                    Parity::Odd => 'O',
                };
                write!(f, "{path} ({baud} 8{parity}{stop_bits})")
            }
        }
    }
}
