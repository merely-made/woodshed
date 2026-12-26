//! Keep live library connections and their merge bases on the host.
use crate::shared::{
    OpenProject,
    worker::{SharedCommand, SharedUpdate},
};
use hocket_app::{
    HocketApp, LibraryCommand, LibrarySource, LibraryUpdate, Listed, Notice, Side, Title, Update,
};
use music_records::{Records, projects::Project};
use std::sync::Arc;

struct Connection {
    source: LibrarySource,
    open: Arc<dyn OpenProject>,
    basis: Records,
}

#[derive(Default)]
pub(super) struct Connections {
    revision: u64,
    held: Vec<Connection>,
}

impl Connections {
    fn get(&self, key: LibrarySource) -> Result<&Connection, String> {
        self.held
            .iter()
            .find(|entry| entry.source == key)
            .ok_or_else(|| "project source is no longer open".into())
    }

    fn retain(&mut self, open: Arc<dyn OpenProject>, basis: Records) -> LibrarySource {
        self.revision = self.revision.wrapping_add(1);
        let source = LibrarySource {
            id: open.id(),
            revision: self.revision,
        };
        self.held.push(Connection {
            source,
            open,
            basis,
        });
        source
    }

    pub(super) fn command(&self, cmd: LibraryCommand) -> Result<SharedCommand, String> {
        Ok(match cmd {
            LibraryCommand::Open => SharedCommand::Open,
            LibraryCommand::List => SharedCommand::List,
            LibraryCommand::Remove(id) => SharedCommand::Remove(id),
            LibraryCommand::Fetch(id) => SharedCommand::Fetch(id),
            LibraryCommand::Refresh { source, side } => SharedCommand::Refresh {
                open: self.get(source)?.open.clone(),
                side: side.map(|s| match s {
                    Side::This => domain_store::Side::This,
                    Side::Other => domain_store::Side::Other,
                }),
            },
            LibraryCommand::Keep {
                source,
                title,
                bundle,
                media,
            } => {
                let base = source.map(|key| self.get(key)).transpose()?;
                SharedCommand::Keep {
                    open: base.map(|b| b.open.clone()),
                    basis: base.map(|b| b.basis.clone()).unwrap_or_default(),
                    project: Project {
                        title: music_records::projects::Title {
                            name: title.name,
                            named_at_ms: title.named_at_ms,
                        },
                        bundle,
                    },
                    media,
                }
            },
        })
    }

    pub(super) fn reply(&mut self, update: SharedUpdate) -> LibraryUpdate {
        match update {
            SharedUpdate::Listed(rows) => LibraryUpdate::Listed(listed(rows)),
            SharedUpdate::Removed(id, rows) => LibraryUpdate::Removed(id, listed(rows)),
            SharedUpdate::Fetched(file) | SharedUpdate::Refreshed(file) => LibraryUpdate::Fetched {
                source: self.retain(file.open, file.basis),
                title: title(file.title),
                loaded: file.loaded,
            },
            SharedUpdate::Kept(file) => LibraryUpdate::Kept {
                source: self.retain(file.open, file.basis),
                title: title(file.title),
                behind: file.behind,
            },
        }
    }

    pub(super) fn poll(&mut self, app: &mut HocketApp) {
        let current = app.open_source();
        let staged = app.staged_source();
        self.held
            .retain(|c| Some(c.source) == current.map(|(_, s)| s) || Some(c.source) == staged);
        let Some((ticket, source)) = current else {
            return;
        };
        let Ok(connection) = self.get(source) else {
            return;
        };
        let open = &connection.open;
        let reply = |notice| ticket.reply(Update::Notice { source, notice });
        if open.arrived() && !app.other_device_changed() {
            app.apply(reply(Notice::Changed));
        }
        if let Some(reason) = open.difference() {
            if app.other_device_differs() != Some(&reason) {
                app.apply(reply(Notice::Conflict(reason)));
            }
        }
        if !app.recorder.missing_media.is_empty() {
            let audio = open.late_audio();
            if !audio.is_empty() {
                app.apply(reply(Notice::Audio(audio)));
            }
        }
    }
}

fn title(t: music_records::projects::Title) -> Title {
    Title {
        name: t.name,
        named_at_ms: t.named_at_ms,
    }
}
fn listed(rows: Vec<crate::shared::Listed>) -> Vec<Listed> {
    rows.into_iter()
        .map(|r| Listed {
            id: r.id,
            title: title(r.title),
            changed_at_ms: r.changed_at_ms,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::{Fetched, KeptProject, Library, Projects};
    use domain_store::test_support::SyntheticMere;
    use hocket_app::{Command, RecorderMount, Services};

    #[test]
    fn open_and_staged_projects_keep_distinct_library_connections_until_discard() {
        let mut db = Projects::new(SyntheticMere::default(), Arc::new(|| {}));
        let mut connections = Connections::default();
        let mut app = HocketApp::new(
            RecorderMount::new(1),
            Services {
                library: true,
                ..Services::default()
            },
        );
        let open = app.drain_requests().next().unwrap();
        assert!(app.apply(open.ticket.reply(Update::Library(
            connections.reply(SharedUpdate::Listed(db.list().unwrap()))
        ))));
        let mut save = |app: &mut HocketApp, connections: &mut Connections| {
            app.choose_project_to_save();
            let request = app.drain_requests().next().unwrap();
            let Command::Library(cmd) = request.command else {
                panic!()
            };
            let SharedCommand::Keep {
                open,
                basis,
                project,
                media,
            } = connections.command(cmd).unwrap()
            else {
                panic!()
            };
            let open = open.unwrap_or_else(|| {
                db.open(project.bundle.session.id, &project.title.name)
                    .unwrap()
            });
            let (basis, behind) = open.keep(&basis, &project, &media).unwrap();
            let kept = KeptProject {
                open,
                basis,
                behind,
                title: project.title,
            };
            assert!(
                app.apply(
                    request
                        .ticket
                        .reply(Update::Library(connections.reply(SharedUpdate::Kept(kept))))
                )
            );
        };
        *app.project_name_mut() = cambium::TextInput::new("Take one");
        save(&mut app, &mut connections);
        assert!(!app.is_dirty());
        let first = app.open_source().unwrap().1;
        *app.project_name_mut() = cambium::TextInput::new("Take two");
        save(&mut app, &mut connections);
        connections.poll(&mut app);
        assert!(connections.get(first).is_err());
        let current = app.open_source().unwrap().1;
        *app.project_name_mut() = cambium::TextInput::new("Unsaved rename");
        app.open_kept_project(current.id);
        let request = app.drain_requests().next().unwrap();
        let open = db.open(current.id, "").unwrap();
        let (basis, title, loaded) = open.fetch().unwrap();
        let fetched = Fetched {
            open,
            title,
            basis,
            loaded,
        };
        assert!(app.apply(request.ticket.reply(Update::Library(
            connections.reply(SharedUpdate::Fetched(fetched))
        ))));
        connections.poll(&mut app);
        let staged = app.staged_source().unwrap();
        assert_ne!(current, staged);
        assert_eq!(connections.held.len(), 2);
        app.discard_for_preservation();
        connections.poll(&mut app);
        assert!(connections.get(current).is_err());
        assert!(connections.get(staged).is_ok());
        assert_eq!(app.project_label(), "Take two");
    }
}
