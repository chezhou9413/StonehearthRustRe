# Security policy

Original Chinese document: [SECURITY.md](SECURITY.md)

## Reporting vulnerabilities

Use [GitHub private vulnerability reporting](https://github.com/chezhou9413/StonehearthRustRe/security/advisories/new) to submit the affected commit, runtime environment, triggering conditions, scope of impact, and minimal reproduction steps. First remove sensitive information such as tokens, local paths, other players' identities, and connection addresses. Avoid disclosing exploitation details in public issues or PRs before a fix is released.

Please use [private vulnerability reporting](https://github.com/chezhou9413/StonehearthRustRe/security/advisories/new). Include the affected commit, impact and minimal reproduction steps. Remove personal data and credentials.

## Using player mods

- Native DLLs execute inside the game or server process and have the permissions of that process. Verify the publisher, source code, and binary origin before enabling them.
- Source patches are compiled locally into a custom program. Review the patch contents and dependencies before starting a build, and use a separate output directory.
- Content verification in multiplayer is used to detect differences between the two sides. Matching hashes do not prove that a mod is safe. Do not trust unknown DLLs just because you are joining a server.
- The game installation directory is only used to read external resources. Remove local configuration and player data before sharing the project, log excerpts, or reproduction materials.
