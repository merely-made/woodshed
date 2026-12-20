use super::{
    CheckOutcome, NextStep, UpdateSettings, UpdateStatus, UpdateTransport, after_download, decide,
};

pub const EXIT_FAILED: i32 = 1;

pub fn run_update_now<T: UpdateTransport>(transport: T, settings: UpdateSettings) -> i32 {
    println!("hocket {}", transport.current_version());
    println!("policy: {}", settings.policy.as_str());

    if let Err(why) = transport.availability() {
        println!("{}", UpdateStatus::Unsupported(why).summary());
        return EXIT_FAILED;
    }
    if !settings.policy.checks() {
        println!("{}", UpdateStatus::Disabled.summary());
        return 0;
    }

    println!("{}", UpdateStatus::Checking.summary());
    let outcome = match transport.check(settings.channel) {
        Ok(outcome) => outcome,
        Err(reason) => {
            println!(
                "{}",
                UpdateStatus::Failed {
                    during: "check",
                    reason,
                }
                .summary()
            );
            return EXIT_FAILED;
        }
    };

    let version = match &outcome {
        CheckOutcome::UpToDate => {
            println!(
                "{}",
                UpdateStatus::UpToDate {
                    current: transport.current_version(),
                }
                .summary()
            );
            return 0;
        }
        CheckOutcome::Update(version) => version.clone(),
    };

    match decide(settings, &outcome) {
        NextStep::Rest => {
            println!("{}", UpdateStatus::Available { version }.summary());
            0
        }
        NextStep::AskUser(version) => {
            println!("{}", UpdateStatus::Available { version }.summary());
            println!(
                "policy {} does not download; change the device update setting to Automatic to apply",
                settings.policy.as_str()
            );
            0
        }
        NextStep::Download(version) => {
            println!(
                "{}",
                UpdateStatus::Downloading {
                    version: version.clone(),
                }
                .summary()
            );
            if let Err(reason) = transport.download(&version) {
                println!(
                    "{}",
                    UpdateStatus::Failed {
                        during: "download",
                        reason,
                    }
                    .summary()
                );
                return EXIT_FAILED;
            }
            println!("{}", after_download(settings, version).summary());

            println!("applying");
            match transport.apply_and_restart() {
                Ok(()) => {
                    println!("applied");
                    0
                }
                Err(reason) => {
                    println!(
                        "{}",
                        UpdateStatus::Failed {
                            during: "restart",
                            reason,
                        }
                        .summary()
                    );
                    EXIT_FAILED
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::{UpdateChannel, UpdatePolicy, Unsupported};
    use std::sync::{Arc, Mutex};

    #[derive(Clone)]
    struct FakeTransport {
        availability: Result<(), Unsupported>,
        check: Result<CheckOutcome, String>,
        downloaded: Arc<Mutex<Vec<String>>>,
        applied: Arc<Mutex<bool>>,
    }

    impl FakeTransport {
        fn offering(version: &str) -> Self {
            Self {
                availability: Ok(()),
                check: Ok(CheckOutcome::Update(version.to_string())),
                downloaded: Arc::new(Mutex::new(Vec::new())),
                applied: Arc::new(Mutex::new(false)),
            }
        }
    }

    impl UpdateTransport for FakeTransport {
        fn availability(&self) -> Result<(), Unsupported> {
            self.availability.clone()
        }
        fn current_version(&self) -> String {
            "0.1.0".into()
        }
        fn check(&self, _channel: UpdateChannel) -> Result<CheckOutcome, String> {
            self.check.clone()
        }
        fn download(&self, version: &str) -> Result<(), String> {
            self.downloaded.lock().unwrap().push(version.to_string());
            Ok(())
        }
        fn apply_and_restart(&self) -> Result<(), String> {
            *self.applied.lock().unwrap() = true;
            Ok(())
        }
    }

    fn settings(policy: UpdatePolicy) -> UpdateSettings {
        UpdateSettings {
            policy,
            ..Default::default()
        }
    }

    #[test]
    fn automatic_downloads_and_applies() {
        let transport = FakeTransport::offering("0.2.0");
        let code = run_update_now(transport.clone(), settings(UpdatePolicy::Automatic));
        assert_eq!(code, 0);
        assert_eq!(&*transport.downloaded.lock().unwrap(), &["0.2.0"]);
        assert!(*transport.applied.lock().unwrap(), "should have applied");
    }

    #[test]
    fn notify_only_reports_without_fetching() {
        let transport = FakeTransport::offering("0.2.0");
        let code = run_update_now(transport.clone(), settings(UpdatePolicy::NotifyOnly));
        assert_eq!(code, 0, "finding an update is not a failure");
        assert!(
            transport.downloaded.lock().unwrap().is_empty(),
            "notify-only must not fetch, even when driven from a terminal"
        );
        assert!(!*transport.applied.lock().unwrap());
    }

    #[test]
    fn an_uninstalled_build_exits_nonzero() {
        let mut transport = FakeTransport::offering("0.2.0");
        transport.availability = Err(Unsupported::NotInstalled);
        assert_eq!(
            run_update_now(transport, settings(UpdatePolicy::Automatic)),
            EXIT_FAILED
        );
    }

    #[test]
    fn a_failed_check_exits_nonzero() {
        let mut transport = FakeTransport::offering("0.2.0");
        transport.check = Err("feed unreachable".into());
        assert_eq!(
            run_update_now(transport, settings(UpdatePolicy::Automatic)),
            EXIT_FAILED
        );
    }

    #[test]
    fn up_to_date_exits_zero_without_applying() {
        let mut transport = FakeTransport::offering("0.2.0");
        transport.check = Ok(CheckOutcome::UpToDate);
        let code = run_update_now(transport.clone(), settings(UpdatePolicy::Automatic));
        assert_eq!(code, 0);
        assert!(!*transport.applied.lock().unwrap());
    }

    #[test]
    fn policy_off_does_not_even_check() {
        let transport = FakeTransport::offering("0.2.0");
        let code = run_update_now(transport.clone(), settings(UpdatePolicy::Off));
        assert_eq!(code, 0);
        assert!(transport.downloaded.lock().unwrap().is_empty());
    }
}
