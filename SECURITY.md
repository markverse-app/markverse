# Security policy

## Reporting a vulnerability

Use GitHub's **private vulnerability reporting** for this repository. Do not open a public issue containing credentials, private documents, model keys, or sensitive reproduction data.

Include the affected commit or release, operating system, minimal reproduction, expected and actual behavior, and potential impact. A maintainer will coordinate the fix and disclosure.

## Supported versions

Security fixes are applied to `main` and shipped in the latest `0.1.x` release.

## Security model

Markdown files, linked resources, and model output are untrusted data.

- Preview and export must not silently execute active content from a document.
- File operations must protect unsaved changes and handle external modifications explicitly.
- Document content must not be sent to a model or network service without the user's chosen context and provider.
- Model output must be shown for review before it changes a document, and accepted edits must remain undoable.
- Credentials must use the operating system's secret store when provider settings are implemented.
- Logs and issue attachments must not contain document contents or secrets unless the user deliberately includes them.

The application persists local documents and recovery data. Optional BYOK AI assistance and remote HTTPS image loading are both disabled by default; enabling AI stores provider API keys in the operating system keyring and only sends explicitly chosen context. HTTP(S) links open only on explicit activation. Recovery and configuration data is not encrypted.

## Code signing policy

Free code signing provided by [SignPath.io](https://signpath.io), certificate by [SignPath Foundation](https://signpath.org).

- **Privacy and network behavior**: This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it (see [PRIVACY.md](PRIVACY.md)).
- **Build and signing process**: Signed release binaries are built directly from public source code on GitHub Actions (`.github/workflows/release.yml`) using pinned dependencies (`Cargo.lock`), published with SHA256 checksums (`SHA256SUMS.txt`), and submitted to SignPath.io for signing.
- **Roles and approvals**:
  - **Committers and reviewers**: Maintainers of the `markverse-app` organization review pull requests before merging to `main`.
  - **Approvers**: Project maintainers authorize release tags and SignPath signing requests.
