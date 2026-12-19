// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]

use systemd_firstboot::{parse_locale_conf, valid_hostname};

#[test]
fn hostname_validation_and_locale_conf_parsing() {
    // Arrange & Act & Assert
    assert!(valid_hostname("sigmaos-host"));
    assert!(!valid_hostname("bad_host!"));
    assert!(!valid_hostname(""));
    let kvs = parse_locale_conf("LANG=en_US.UTF-8\n# comment\n");
    assert_eq!(kvs, vec![("LANG".to_string(), "en_US.UTF-8".to_string())]);
}
