use std::cmp::Ordering;

/// Which update channel a release tag belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReleaseChannel {
    /// A plain semver release without a pre-release part.
    Stable,
    /// An explicit beta, e.g. `v1.2.0-beta`, `v1.2.0-beta.1` or `v1.2.0-beta2`.
    /// Release candidates, nightlies, alphas and untagged builds are *not* beta.
    Beta,
    /// Anything else: RC, nightly, alpha, preview, non-semver/untagged tags.
    Other,
}

/// A release tag such as `v0.13.0` or `0.13.0`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseVersion {
    /// Version without a leading `v`, exactly as it appears in the tag.
    pub raw: String,
    /// Parsed semver, when possible.
    pub parsed: Option<semver::Version>,
}

impl ReleaseVersion {
    pub fn parse(tag: &str) -> Self {
        let raw = tag.trim().trim_start_matches(['v', 'V']).to_string();
        let parsed = semver::Version::parse(&raw).ok();
        Self { raw, parsed }
    }

    /// Compare two versions. Falls back to natural string ordering when either
    /// side is not semver, so odd tags still behave predictably.
    pub fn cmp_version(&self, other: &Self) -> Ordering {
        match (&self.parsed, &other.parsed) {
            (Some(a), Some(b)) => a.cmp(b),
            _ => self.raw.cmp(&other.raw),
        }
    }

    pub fn is_newer_than(&self, installed: &str) -> bool {
        let installed = ReleaseVersion::parse(installed);
        self.cmp_version(&installed) == Ordering::Greater
    }

    /// Classifies the tag into the stable, explicit-beta or other channel.
    pub fn channel(&self) -> ReleaseChannel {
        let Some(parsed) = &self.parsed else {
            return ReleaseChannel::Other;
        };
        if parsed.pre.is_empty() {
            return ReleaseChannel::Stable;
        }
        let first = parsed.pre.as_str().split('.').next().unwrap_or("");
        if is_beta_identifier(first) {
            ReleaseChannel::Beta
        } else {
            ReleaseChannel::Other
        }
    }
}

fn is_beta_identifier(identifier: &str) -> bool {
    let lower = identifier.to_ascii_lowercase();
    if lower == "beta" {
        return true;
    }
    match lower.strip_prefix("beta") {
        // Accept `beta1`, `beta-1`, `beta2` but not arbitrary words like `betafoo`.
        Some(rest) => {
            !rest.is_empty()
                && rest
                    .chars()
                    .all(|c| c.is_ascii_digit() || c == '-')
        }
        None => false,
    }
}

impl std::fmt::Display for ReleaseVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_v_and_compares() {
        let latest = ReleaseVersion::parse("v0.17.0");
        assert_eq!(latest.raw, "0.17.0");
        assert!(latest.is_newer_than("0.16.9"));
        assert!(!latest.is_newer_than("0.17.0"));
        assert!(!latest.is_newer_than("0.18.0"));
    }

    #[test]
    fn compares_prereleases() {
        let latest = ReleaseVersion::parse("v1.0.0-beta.2");
        assert!(latest.is_newer_than("1.0.0-beta.1"));
        assert!(!latest.is_newer_than("1.0.0"));
    }

    #[test]
    fn classifies_release_channels() {
        assert_eq!(ReleaseVersion::parse("v0.24.6").channel(), ReleaseChannel::Stable);
        assert_eq!(ReleaseVersion::parse("0.24.6+build").channel(), ReleaseChannel::Stable);

        assert_eq!(ReleaseVersion::parse("v1.0.0-beta").channel(), ReleaseChannel::Beta);
        assert_eq!(ReleaseVersion::parse("v1.0.0-beta.1").channel(), ReleaseChannel::Beta);
        assert_eq!(ReleaseVersion::parse("v1.0.0-beta2").channel(), ReleaseChannel::Beta);
        assert_eq!(ReleaseVersion::parse("v1.0.0-beta-2").channel(), ReleaseChannel::Beta);

        for tag in [
            "v0.24.0-rc.1",
            "v0.24.6-nightly.20261228.1.g364af956a07d",
            "v1.0.0-alpha.1",
            "v1.0.0-preview.1",
            "v1.0.0-betafoo",
            "untagged-d44b36947093edc2685d",
            "latest",
        ] {
            assert_eq!(ReleaseVersion::parse(tag).channel(), ReleaseChannel::Other, "{tag}");
        }
    }
}
