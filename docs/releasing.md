# Releasing Haven Native

Routine contributions go through [the contributor guide](../CONTRIBUTING.md). Reserve the following steps for an approved release. A version tag can publish an update to real installations.

## Prepare a release PR

1. Branch from current `main`. Update `Cargo.toml` and the client entry in `Cargo.lock`. Review the runtime dependency list from CI against [the notices](../THIRD-PARTY-NOTICES.txt) and update their version header. Set the short version and build number in [Info.plist](../packaging/Info.plist).
2. Review the [in-app guide](../src/desktop/news.rs), its screenshots, [preview cases](../examples/whats-new/examples.json) and [reviewed version](../src/desktop/news/tests.rs). Run `python3 dev.py preview whats-new` and inspect the desktop and compact versions.
3. Update the [README](../README.md#choose-a-build) tag and eight download links. Write `docs/releases/<version>.md` using [the alpha.14 notes](releases/0.0.2-alpha.14.md) as a starting point. Include user actions, limitations, upgrade instructions and the eight versioned downloads. Use fictional screenshots and tag-specific links.
4. Run `python3 dev.py release-check` and `python3 dev.py check`. Review the PR diff and the **native-previews** artifact. Check the OSV reports. Keep the compiler pin and scanner versions current through reviewed PRs. When updating OSV, update both the Google workflow commit and the Linux binary version and SHA-256 in [osv.yml](../.github/workflows/osv.yml).
5. In **Actions → Native desktop builds → Run workflow**, choose the candidate branch and leave both options off. Review all four package jobs and the eight downloads across their artifacts. **Examples** only builds the renderer. **Verify** checks an already published version and takes precedence. A manual run cannot sign or publish.

## Publish a reviewed commit

Merge the PR once **Haven checks** passes. Wait for the **Rust checks** push run on the new `main` SHA. The **Linux checks** job must actually have run. Confirm the commit still heads `main` and review the exact version before an administrator creates the matching `v<version>` tag on that SHA. Never move a published tag.

The [native workflow](../.github/workflows/native.yml) repeats OSV, validates metadata, checks the tag and full push run, then builds Linux x64, Windows x64 and both Mac architectures. It checks eligibility again before signing and publication. Only the release job uses the `release` environment. Only its signing step receives `HAVEN_RELEASE_SIGNING_KEY`. Treat changes to workflows, packaging, public keys and updater URLs as security-sensitive.

The workflow uploads a draft, compares the notes, sizes, hashes, signature and twelve-file inventory, then publishes. If verification fails, inspect the draft and the failing job. Do not publish it manually or replace an already published file. A failed public check happens after publication and does not withdraw the release.

## Check the public update

The read-only verification job fetches the release feed, downloads all twelve files and validates the signed manifest and checksums. It passes the public entries from that feed to the previous Linux client's version selector. The old client downloads and verifies the two signed packages in a disposable directory. It tests a failed launch, restoration of the old executable, a successful swap and the version health check. Review the **release-verification** artifact. The test does not operate the graphical install button. Record separate Windows and Mac installation results, along with any device or live-call checks.

To repeat verification, run **Native desktop builds** at the latest published source with **Verify** selected. This needs the same notes and version as the current release. The upgrade test expects the previous client to discover that version as its newest available update.

## Repository setup

Require PRs and **Haven checks** on `main`. Restrict `v*` tags to release administrators and limit the `release` environment to matching tags. Store the signing key as an environment secret when provisioning signing. Moving an existing repository secret requires the original key and a verified migration. Never print a secret or put it in an artifact. Forks must supply their own update keys and change [the upstream feed](../src/updates/release.rs) and the expected download URLs in [the release checker](../tools/release.py) before distributing builds.
