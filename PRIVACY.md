# Privacy Policy

MarkVerse is a local-first desktop Markdown reader and editor.

## No telemetry or analytics

MarkVerse does **not** collect, store, or transmit telemetry, usage analytics, crash reports, or personal data to MarkVerse maintainers or any third party.

## Local data

Documents, preferences, recent file lists, optional local AI conversation history, and crash-recovery checkpoints are stored locally on your device. You can disable or clear local AI conversation history at any time in Settings.

## User-initiated network features

MarkVerse will not transfer any information to other networked systems unless specifically requested or configured by the user:

- **Update checks**: When enabled or manually triggered by the user, MarkVerse fetches public release metadata and release binaries from GitHub (`github.com` / `api.github.com`) or the user-selected mirror (`cnb.cool`).
- **BYOK AI assistance (disabled by default)**: If you configure an AI provider and invoke an AI action, MarkVerse sends only the explicitly selected document context to the API endpoint you configured. API keys are stored locally in your operating system keyring.
- **S3 image hosting (disabled by default)**: If you configure an S3-compatible bucket and upload an image, MarkVerse uploads that image directly to your configured endpoint.
- **Remote HTTPS images (disabled by default)**: If enabled in Settings, Markdown images pointing to `https://` URLs are fetched from their host to render inline.
- **External links**: Clicking a link opens it in your default browser only on explicit user action.

## Contact

For privacy or security questions, please open an issue at https://github.com/markverse-app/markverse/issues or use GitHub's private vulnerability reporting.
