use core::fmt;

pub const IMPLIED_STM_VERSION: Version = Version {
    major: 1,
    minor: 2,
    patch: 2,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u16,
    pub minor: u16,
    pub patch: u16,
}

impl Version {
    pub fn parse(text: &str) -> Option<Version> {
        let mut parts = text.split('.').filter_map(|part| {
            let digits: heapless_digits::Digits =
                part.chars().filter(char::is_ascii_digit).collect();
            digits.parse()
        });

        let major = parts.next()?;
        let minor = parts.next().unwrap_or(0);
        let patch = parts.next().unwrap_or(0);

        Some(Version {
            major,
            minor,
            patch,
        })
    }
}

mod heapless_digits {
    pub struct Digits {
        buf: [u8; 8],
        len: usize,
        overflowed: bool,
    }

    impl FromIterator<char> for Digits {
        fn from_iter<T: IntoIterator<Item = char>>(iter: T) -> Self {
            let mut out = Digits {
                buf: [0; 8],
                len: 0,
                overflowed: false,
            };
            for c in iter {
                if out.len == out.buf.len() {
                    out.overflowed = true;
                    break;
                }
                out.buf[out.len] = c as u8;
                out.len += 1;
            }
            out
        }
    }

    impl Digits {
        pub fn parse(&self) -> Option<u16> {
            if self.len == 0 || self.overflowed {
                return None;
            }
            let mut value: u32 = 0;
            for &b in &self.buf[..self.len] {
                value = value * 10 + u32::from(b - b'0');
                if value > u16::MAX as u32 {
                    return None;
                }
            }
            Some(value as u16)
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Banner {
    pub stm: Version,
    pub esp: Version,
    pub stm_was_implied: bool,
}

impl Banner {
    pub fn parse(text: &str) -> Option<Banner> {
        let text = text.trim_end_matches(['\n', '\r']);

        if let Some(rest) = text.strip_prefix('S') {
            let (stm, esp) = rest.split_once("_E")?;
            return Some(Banner {
                stm: Version::parse(stm)?,
                esp: Version::parse(esp)?,
                stm_was_implied: false,
            });
        }

        if let Some(rest) = text.strip_prefix("@version ") {
            return Some(Banner {
                stm: IMPLIED_STM_VERSION,
                esp: Version::parse(rest)?,
                stm_was_implied: true,
            });
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::format;

    #[test]
    fn parses_the_two_processor_banner() {
        let b = Banner::parse("S1.2.3_E2.7.0\n").unwrap();
        assert_eq!(
            b.stm,
            Version {
                major: 1,
                minor: 2,
                patch: 3
            }
        );
        assert_eq!(
            b.esp,
            Version {
                major: 2,
                minor: 7,
                patch: 0
            }
        );
        assert!(!b.stm_was_implied);
    }

    #[test]
    fn parses_the_legacy_single_version_banner_and_flags_the_assumption() {
        let b = Banner::parse("@version 2.7.0\n").unwrap();
        assert_eq!(
            b.esp,
            Version {
                major: 2,
                minor: 7,
                patch: 0
            }
        );
        assert_eq!(b.stm, IMPLIED_STM_VERSION);
        assert!(
            b.stm_was_implied,
            "a caller must be able to tell an assumed version from a reported one"
        );
    }

    #[test]
    fn tolerates_a_missing_newline_and_crlf() {
        assert!(Banner::parse("S1.2.3_E2.7.0").is_some());
        assert!(Banner::parse("S1.2.3_E2.7.0\r\n").is_some());
    }

    #[test]
    fn short_versions_fill_with_zero() {
        assert_eq!(
            Version::parse("2.7"),
            Some(Version {
                major: 2,
                minor: 7,
                patch: 0
            })
        );
        assert_eq!(
            Version::parse("3"),
            Some(Version {
                major: 3,
                minor: 0,
                patch: 0
            })
        );
    }

    #[test]
    fn rejects_things_that_are_not_banners() {
        assert!(Banner::parse(r#"{"jsonrpc":"2.0","id":1}"#).is_none());
        assert!(Banner::parse("").is_none());
        assert!(
            Banner::parse("S1.2.3").is_none(),
            "missing the _E separator"
        );
        assert!(Banner::parse("Snonsense_Emore").is_none());
        assert!(Banner::parse("@version ").is_none());
    }

    #[test]
    fn a_leading_v_is_ignored_the_way_the_vendor_ignores_it() {
        let expected = Version {
            major: 1,
            minor: 2,
            patch: 3,
        };
        assert_eq!(Version::parse("V1.2.3"), Some(expected));
        assert_eq!(Version::parse("v1.2.3"), Some(expected));
        assert_eq!(Version::parse("1.2.3"), Some(expected));
        assert_eq!(Banner::parse("SV1.2.3_EV1.3.0").unwrap().stm, expected);
    }

    #[test]
    fn the_reference_instruments_versions_parse() {
        let stm = Version {
            major: 1,
            minor: 2,
            patch: 3,
        };
        let esp = Version {
            major: 1,
            minor: 3,
            patch: 0,
        };
        for text in ["S1.2.3_E1.3.0", "SV1.2.3_EV1.3.0"] {
            let banner = Banner::parse(text).unwrap_or_else(|| panic!("failed to parse {text}"));
            assert_eq!(banner.stm, stm);
            assert_eq!(banner.esp, esp);
            assert!(!banner.stm_was_implied);
        }
    }

    #[test]
    fn extra_components_are_ignored_and_digitless_ones_dropped() {
        assert_eq!(
            Version::parse("1.2.3.4"),
            Some(Version {
                major: 1,
                minor: 2,
                patch: 3
            }),
            "the vendor takes the first three and ignores the rest"
        );
        assert!(
            Version::parse("nonsense").is_none(),
            "a component with no digits yields nothing to parse"
        );
        assert!(Version::parse("").is_none());
        assert_eq!(
            Version::parse("999999.1.2"),
            Some(Version {
                major: 1,
                minor: 2,
                patch: 0
            })
        );
    }

    #[test]
    fn versions_display_and_order() {
        assert_eq!(format!("{}", Version::parse("2.7.1").unwrap()), "2.7.1");
        assert!(Version::parse("2.7.0") < Version::parse("2.7.1"));
        assert!(Version::parse("1.9.9") < Version::parse("2.0.0"));
    }
}
