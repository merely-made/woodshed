//! Keep live library connections and their merge bases on the host.
use crate::shared::{
    OpenProject,
    worker::{SharedCommand, SharedUpdate},
};
use domain_store::{
    Resident,
    choices::Location,
    places::{Action, Event, Panel},
};
use hocket_app::{
    HocketApp, LibraryCommand, LibrarySource, LibraryUpdate, Listed, Notice, Side, Title, Update,
};
use music_records::{Records, projects::Project};
use ostiary::declaration::AppDeclaration;
use std::sync::Arc;

struct Picker {
    panel: Panel,
    app: &'static str,
    declaration: AppDeclaration,
    selected: Option<Location>,
    name: Option<(Location, String)>,
    browsing: Option<(Location, String)>,
}

struct Connection {
    source: LibrarySource,
    open: Arc<dyn OpenProject>,
    basis: Records,
}

#[derive(Default)]
pub struct Connections {
    picker: Option<Picker>,
    location: Option<Location>,
    revision: u64,
    held: Vec<Connection>,
}

impl Connections {
    pub fn enable_places(
        &mut self,
        app: &'static str,
        declaration: AppDeclaration,
        wake: armillary::Wake,
    ) {
        let mut panel = Panel::default();
        panel.set_wake(wake);
        self.picker = Some(Picker {
            panel,
            app,
            declaration,
            selected: None,
            name: None,
            browsing: None,
        });
    }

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

    pub(crate) fn command(&self, cmd: LibraryCommand) -> Result<SharedCommand, String> {
        Ok(match cmd {
            LibraryCommand::Open => SharedCommand::Open,
            LibraryCommand::Choose => {
                let picker = self
                    .picker
                    .as_ref()
                    .ok_or("This library belongs to the host")?;
                SharedCommand::Select {
                    location: picker.selected.ok_or("Choose a library first")?,
                    app: picker.app,
                    declaration: Box::new(picker.declaration.clone()),
                }
            },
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

    pub(crate) fn reply(&mut self, update: SharedUpdate) -> LibraryUpdate {
        match update {
            SharedUpdate::Opened(location, rows) => {
                self.location = Some(location);
                LibraryUpdate::Listed(listed(rows))
            },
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

    pub fn poll(&mut self, app: &mut HocketApp) {
        let current = app.open_source();
        let original = current.and_then(|(_, source)| self.get(source).ok()?.open.location());
        if let Some(picker) = self.picker.as_mut() {
            picker.poll(app, self.location, original);
        }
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

impl Picker {
    fn poll(&mut self, app: &mut HocketApp, library: Option<Location>, original: Option<Location>) {
        let saving = original.or(library);
        self.panel.poll();
        if let Some(request) = app.place_request() {
            match request {
                hocket_app::PlaceRequest::Show => {
                    let focus = app.open_source().and_then(|(_, source)| {
                        original.map(|_| music_records::recording::project_node(source.id))
                    });
                    self.panel.open(
                        self.app,
                        self.declaration.clone(),
                        Resident::configured().endpoint,
                        crate::shared::WORKSPACE,
                        saving,
                        focus,
                    );
                },
                hocket_app::PlaceRequest::Act(action) => {
                    if let Some(Event::Open(location)) = self.panel.act(action) {
                        if app.choose_library() {
                            if let Some(here) = saving {
                                if let Some(name) = self.panel.label(here) {
                                    self.name = Some((here, name.to_owned()));
                                }
                            }
                            self.browsing =
                                self.panel.label(location).map(|n| (location, n.to_owned()));
                            self.selected = Some(location);
                            self.panel.act(Action::Close);
                        }
                    }
                },
            }
        }
        let mut label = saving.map(|location| {
            if let Some(name) = self.panel.label(location) {
                self.name = Some((location, name.to_owned()));
            }
            self.name
                .as_ref()
                .filter(|(l, _)| *l == location)
                .or_else(|| self.browsing.as_ref().filter(|(l, _)| *l == location))
                .map(|(_, name)| name.clone())
                .unwrap_or_else(|| format!("Mere {}", &location.home.0.to_string()[..8]))
        });
        if let (Some(active), Some(original), Some(label)) = (library, original, &mut label) {
            if active != original {
                let name = self
                    .browsing
                    .as_ref()
                    .filter(|(l, _)| *l == active)
                    .map(|(_, n)| n.clone())
                    .unwrap_or_else(|| format!("Mere {}", &active.home.0.to_string()[..8]));
                label.push_str(&format!(" · Library: {name}"));
            }
        }
        app.project_places(
            self.panel.model(),
            label,
            original.is_some() && original != library,
        );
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
        app.project_places(&Default::default(), Some("Original".into()), true);
        assert!(app.choose_library());
        let request = app.drain_requests().next().unwrap();
        assert!(matches!(
            request.command,
            Command::Library(LibraryCommand::Choose)
        ));
        assert!(
            app.apply(
                request
                    .ticket
                    .reply(Update::Library(LibraryUpdate::Listed(Vec::new())))
            )
        );
        assert_eq!(app.open_source().unwrap().1, current);
        assert!(app.is_dirty());
        assert!(!app.preservation_pending());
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
