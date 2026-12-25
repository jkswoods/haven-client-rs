# Security policy

Use [Report a vulnerability](https://github.com/jkswoods/haven-client-rs/security/advisories/new) to contact the Haven Native maintainers privately. You can also open **Security → Advisories → Report a vulnerability** in the upstream repository while signed in to GitHub. If the form is unavailable, open a public issue asking only for a private contact method. Keep all details of the vulnerability private.

## What to include

- The Haven Native version, operating system and installation method.
- What someone could access or change, and the permissions or interaction they would need.
- The smallest reproduction you can provide using fictional accounts and a disposable setup you control. Describe the expected and observed behaviour.
- Any workaround you have verified.

Leave out credentials, tokens, signing material, personal paths, server addresses, real messages and recordings. Avoid public proofs of concept, issues and pull requests that disclose the vulnerability. Coordinate disclosure with the maintainers through the private report.

## Supported builds

This project is in alpha. Security fixes target the latest published client and the next build from `main`. Older alphas may require upgrading. Use [GitHub Releases](https://github.com/jkswoods/haven-client-rs/releases) or the [signed updater](docs/setup.md#updating). Report issues specific to a Haven server, another client or a plugin to that project's maintainers privately.
