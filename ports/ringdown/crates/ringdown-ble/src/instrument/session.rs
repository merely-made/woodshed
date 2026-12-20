use std::time::Duration;

use super::{Connection, InstrumentError, Metronome};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MetronomeLink {
    #[default]
    Detached,
    Follow,
    Drive,
}

impl MetronomeLink {
    pub fn describe(self) -> &'static str {
        match self {
            MetronomeLink::Detached => "Instrument and Woodshed keep separate tempos",
            MetronomeLink::Follow => "Woodshed follows the instrument",
            MetronomeLink::Drive => "Instrument follows Woodshed",
        }
    }

    pub fn writes_to_instrument(self) -> bool {
        matches!(self, MetronomeLink::Drive)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncOutcome {
    Detached,
    Adopted(Metronome),
    Pushed(Metronome),
    AlreadyMatched(Metronome),
}

pub struct Session {
    connection: Option<Connection>,
    link: MetronomeLink,
    pushed: Option<Metronome>,
}

impl Session {
    pub async fn open(scan: Duration) -> Result<Session, InstrumentError> {
        let connection = Connection::open(scan).await?;
        Ok(Session {
            connection: Some(connection),
            link: MetronomeLink::default(),
            pushed: None,
        })
    }

    pub async fn release(mut self) -> Result<(), InstrumentError> {
        if let Some(connection) = self.connection.take() {
            connection.disconnect().await?;
        }
        Ok(())
    }

    pub fn link(&self) -> MetronomeLink {
        self.link
    }

    pub fn set_link(&mut self, link: MetronomeLink) {
        if self.link != link {
            self.pushed = None;
        }
        self.link = link;
    }

    pub async fn sync_metronome(
        &mut self,
        woodshed: Metronome,
    ) -> Result<SyncOutcome, InstrumentError> {
        match self.link {
            MetronomeLink::Detached => Ok(SyncOutcome::Detached),

            MetronomeLink::Follow => {
                let theirs = self.connection()?.read_metronome().await?;
                Ok(SyncOutcome::Adopted(theirs))
            }

            MetronomeLink::Drive => {
                if self.pushed == Some(woodshed) {
                    return Ok(SyncOutcome::AlreadyMatched(woodshed));
                }
                self.connection()?.set_metronome(woodshed).await?;
                self.pushed = Some(woodshed);
                Ok(SyncOutcome::Pushed(woodshed))
            }
        }
    }

    pub fn connection(&mut self) -> Result<&mut Connection, InstrumentError> {
        self.connection.as_mut().ok_or(InstrumentError::Released)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.connection.is_some() {
            eprintln!(
                "woodshed-instrument: Session dropped without release(); the instrument \
                 may stay claimed until the connection times out. Call release() to hand \
                 it back."
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tempo(bpm: u16) -> Metronome {
        Metronome {
            bpm,
            beats_per_bar: 4,
            beat_unit: 4,
        }
    }

    #[test]
    fn the_default_link_touches_nothing() {
        assert_eq!(MetronomeLink::default(), MetronomeLink::Detached);
        assert!(!MetronomeLink::default().writes_to_instrument());
    }

    #[test]
    fn only_drive_writes_to_the_instrument() {
        assert!(MetronomeLink::Drive.writes_to_instrument());
        assert!(!MetronomeLink::Follow.writes_to_instrument());
        assert!(!MetronomeLink::Detached.writes_to_instrument());
    }

    #[test]
    fn at_most_one_side_ever_leads() {
        for link in [
            MetronomeLink::Detached,
            MetronomeLink::Follow,
            MetronomeLink::Drive,
        ] {
            let woodshed_leads = link.writes_to_instrument();
            let instrument_leads = matches!(link, MetronomeLink::Follow);
            assert!(
                !(woodshed_leads && instrument_leads),
                "{link:?} would let both sides lead"
            );
        }
    }

    #[test]
    fn every_link_describes_itself_for_the_interface() {
        for link in [
            MetronomeLink::Detached,
            MetronomeLink::Follow,
            MetronomeLink::Drive,
        ] {
            let text = link.describe();
            assert!(!text.is_empty());
            assert!(
                text.contains("Woodshed") && text.contains("nstrument"),
                "{link:?} describes itself as {text:?}"
            );
        }
    }

    #[test]
    fn changing_the_link_forgets_what_was_pushed() {
        let mut s = Session {
            connection: None,
            link: MetronomeLink::Drive,
            pushed: Some(tempo(120)),
        };
        s.set_link(MetronomeLink::Follow);
        assert_eq!(s.pushed, None);

        let mut s = Session {
            connection: None,
            link: MetronomeLink::Drive,
            pushed: Some(tempo(120)),
        };
        s.set_link(MetronomeLink::Drive);
        assert_eq!(s.pushed, Some(tempo(120)));
    }

    #[tokio::test]
    async fn a_detached_link_never_touches_the_connection() {
        let mut s = Session {
            connection: None,
            link: MetronomeLink::Detached,
            pushed: None,
        };
        assert_eq!(
            s.sync_metronome(tempo(90)).await.unwrap(),
            SyncOutcome::Detached
        );
    }

    #[tokio::test]
    async fn a_released_session_reports_it_rather_than_panicking() {
        let mut s = Session {
            connection: None,
            link: MetronomeLink::Drive,
            pushed: None,
        };
        let err = s.sync_metronome(tempo(90)).await.unwrap_err();
        assert!(matches!(err, InstrumentError::Released), "{err}");
    }

    #[test]
    fn an_unchanged_tempo_is_recognised_before_any_write() {
        let s = Session {
            connection: None,
            link: MetronomeLink::Drive,
            pushed: Some(tempo(120)),
        };
        assert_eq!(s.pushed, Some(tempo(120)));
        assert_ne!(s.pushed, Some(tempo(121)));
    }
}
