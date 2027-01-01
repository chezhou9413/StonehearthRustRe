# Legacy feedback Worker

Original Chinese document: [README.md](README.md)

This directory documents the GitHub forwarding service used by older versions. The new version of the game uses an independently maintained, self-hosted feedback platform; see [Feedback](../../docs/Install-en.md#reporting-a-problem) for player instructions. The following only applies to older clients.

When a player submits feedback from the main menu or Esc menu, the client sends JSON to the Worker's `POST /feedback`. The GitHub App only creates public issues in `chezhou9413/StonehearthRustRe`. Players do not need to log in. The description, game version, category, and selected current environment information are made public. There is no interface for uploading saves or screenshots.

## Finding logs

1. Copy the log ID from the end of the issue. No ID means no logs were attached.
2. In the Cloudflare dashboard, open the Worker `stonehearth-rust-feedback`, go to the bound `REPORTS` namespace, and switch to **KV Pairs**.
3. In **Search keys by prefix**, enter `log:` followed by the full ID, then open the corresponding value to view it. Logs are retained for 30 days and may still contain unidentified personal information; do not forward them directly.

Keys starting with `receipt:` cache the issue number corresponding to submitted content and expire after 10 minutes. KV synchronization is delayed, so concurrent requests may still create duplicates. Request limits apply separately at each Cloudflare node: 2 requests per minute per source, and 6 requests per minute for the entire receiver.

## Updating the service

Deploy from the project root using a logged-in Wrangler 4. Verify the account and Worker name before deploying to avoid creating another set of storage.

```powershell
wrangler deploy --config services/feedback/wrangler.jsonc
```

On first deployment, Wrangler creates and binds KV. Updates to the existing service retain the Worker Secret `GITHUB_APP`. This value is JSON containing the GitHub App's `clientId` and `pkcs8`. The latter is the private key's PKCS#8 DER data encoded as a Base64 string. Configure it only as an encrypted Secret in Cloudflare; never write it to source code, the client, installers, or ordinary variables. The app only needs read/write access to Issues and read access to metadata in the target repository.

If you change the receiving domain, update the `ENDPOINT` of `crates/sh_client/src/feedback/report.rs` accordingly and repackage.
