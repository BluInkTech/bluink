// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! Colour for a person at the terminal. Everything else stays uncoloured, and
//! ink and paper are always the terminal's own, so light and dark themes work.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Colour {
    None,
    /// The 256-colour palette, for terminals that may lack 24-bit colour.
    Indexed,
    True,
}

impl Colour {
    pub(super) fn detect(interactive: bool) -> Self {
        if !interactive || std::env::var_os("NO_COLOR").is_some() {
            return Self::None;
        }
        // Enables escape sequences in the classic Windows console host.
        #[cfg(windows)]
        if !crossterm::ansi_support::supports_ansi() {
            return Self::None;
        }
        // Every Windows console that accepts escape sequences has 24-bit colour.
        if cfg!(windows)
            || matches!(
                std::env::var("COLORTERM").as_deref(),
                Ok("truecolor" | "24bit")
            )
        {
            Self::True
        } else {
            Self::Indexed
        }
    }
}

/// The logo's colours. Blue doubles as the accent for labels and addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shade {
    Blue,
    Grey,
    Indigo,
}

impl Shade {
    fn code(self, colour: Colour, layer: u8) -> String {
        let (rgb, index) = match self {
            Self::Blue => ((0x00, 0x89, 0xd1), 32),
            Self::Grey => ((0xcc, 0xcc, 0xcc), 252),
            Self::Indigo => ((0x49, 0x50, 0xba), 61),
        };
        match colour {
            Colour::None => String::new(),
            Colour::Indexed => format!("\x1b[{layer}8;5;{index}m"),
            Colour::True => format!("\x1b[{layer}8;2;{};{};{}m", rgb.0, rgb.1, rgb.2),
        }
    }

    pub(super) fn foreground(self, colour: Colour) -> String {
        self.code(colour, 3)
    }

    pub(super) fn background(self, colour: Colour) -> String {
        self.code(colour, 4)
    }
}

#[derive(Clone, Copy)]
pub(super) enum Look {
    Bold,
    Dim,
    Problem,
    Accent,
}

pub(super) fn paint(colour: Colour, look: Look, value: &str) -> String {
    if colour == Colour::None || value.is_empty() {
        return value.to_owned();
    }
    let start = match look {
        Look::Bold => "\x1b[1m".to_owned(),
        Look::Dim => "\x1b[2m".to_owned(),
        Look::Problem => "\x1b[31m".to_owned(),
        Look::Accent => Shade::Blue.foreground(colour),
    };
    format!("{start}{value}\x1b[0m")
}
