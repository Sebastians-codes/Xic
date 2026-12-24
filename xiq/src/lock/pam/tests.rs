//! With PAM itself, from a folder of the test's own: modules that always say
//! yes or no, so no password is ever tried.

use super::*;

struct Folder(std::path::PathBuf);

impl Folder {
    fn with(name: &str, files: &[(&str, &str)]) -> Self {
        let path = std::env::temp_dir().join(format!("xiq-pam-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        for (file, text) in files {
            std::fs::write(path.join(file), text).unwrap();
        }
        Self(path)
    }

    fn found(&self) -> Option<Service> {
        find(&[&self.0])
    }

    fn check(&self) -> Result<(), String> {
        check(self.found().unwrap(), Some(&self.0), &Secret::new().unwrap())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const YES: &str = "auth required pam_permit.so\naccount required pam_permit.so\n";

#[test]
fn accepts_a_good_password_on_a_good_account() {
    assert_eq!(Folder::with("good", &[("xiq-lock", YES)]).check(), Ok(()));
}

#[test]
fn rejects_an_account_that_may_not_log_in() {
    let gone = "auth required pam_permit.so\naccount required pam_deny.so\n";
    let said = Folder::with("gone", &[("xiq-lock", gone)]).check().unwrap_err();
    assert!(said.contains("the account"), "{said}");
}

#[test]
fn rejects_a_wrong_password_whatever_the_account() {
    let wrong = "auth required pam_deny.so\naccount required pam_permit.so\n";
    let said = Folder::with("wrong", &[("xiq-lock", wrong)]).check().unwrap_err();
    assert!(said.contains("the password"), "{said}");
}

/// The file installed until now: asked about the account, PAM would go to
/// its "other" service, and nobody could unlock.
#[test]
fn a_file_with_rules_for_passwords_only_gives_way_to_the_logins() {
    let old = "auth include login\n";
    let both = Folder::with("old", &[("xiq-lock", old), ("login", YES), ("other", "account required pam_deny.so\n")]);
    assert_eq!(both.found(), Some(Service { name: "login", account: true }));
    assert_eq!(both.check(), Ok(()));

    let alone = Folder::with("alone", &[("xiq-lock", "auth required pam_permit.so\n"), ("other", "account required pam_deny.so\n")]);
    assert_eq!(alone.found(), Some(Service { name: "xiq-lock", account: false }));
    assert_eq!(alone.check(), Ok(()));
}

#[test]
fn without_our_file_the_logins_unlocks() {
    let found = Folder::with("login", &[("login", YES)]).found();
    assert_eq!(found, Some(Service { name: "login", account: true }));
    assert_eq!(Folder::with("none", &[("sudo", YES)]).found(), None);
}

#[test]
fn rules_for_accounts_are_known_in_every_spelling() {
    for file in ["account include login", " -account required x.so", "@include common-account", "# a\nauth x y\naccount\tinclude login"] {
        assert!(rules_accounts(file), "{file}");
    }
    for file in ["", "# account include login", "auth include login", "@include common-auth"] {
        assert!(!rules_accounts(file), "{file}");
    }
}

#[test]
fn who_is_asked_about_is_who_runs_this() {
    // SAFETY: no arguments, and it cannot fail.
    let uid = unsafe { libc::getuid() };
    let name = user().unwrap().into_string().unwrap();
    let line = std::fs::read_to_string("/etc/passwd").unwrap();
    let line = line.lines().find(|l| l.starts_with(&format!("{name}:"))).unwrap().to_string();
    assert_eq!(line.split(':').nth(2), Some(uid.to_string().as_str()));
}
