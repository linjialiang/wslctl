# Security requirements

## Separate development and deployment

Development environments run isolated tests with fixtures and temporary directories. Never alter actual Windows features, WSL, Docker, SSH, network settings or host configuration during development. Real operations are restricted to authorized, independent and recoverable test systems. A preview or inspection must never install software or rewrite configuration. A guest inspection that starts a distribution must identify that side effect.

## Review before every write

| Area | Required behavior |
| --- | --- |
| Permissions | Bind elevation and continuation to the current SID, target, allowed operation and trusted executable. Recheck under the account lock |
| Instance isolation | Verify GUID, name, version, directory and owner. Reject overlapping directories, links, stale registrations and default-target substitution. Never issue `wsl --shutdown` |
| Existing resources | Create files exclusively. Validate owned files before any permitted replacement. Stop on unknown ownership, conflict, corruption or a changed snapshot |
| Deletion | Confirm exact targets, external ownership and system impact. Preserve linked disk protections. When backups are requested, finish and validate the whole set before unregistering |
| Credentials | Keep private keys, passphrases, tokens and personal data out of arguments, reports, logs and source control. Protect typed input and temporary identity. Use a secure pipe for secret input |
| Network | Validate upstream source, architecture, size, signatures and digests where applicable. Stop on integrity or identity failures. Keep proxies credential-free and local to the tool |
| Releases | Scope write access to the correct project and release job. Verify tag and commit. Never log upload URLs bearing secrets or overwrite a different release |

## Failure review

A package manager lock, blocked system transaction or signature failure requires a stop and inspection. Keep original disks, backups and pending records. Never delete locks, weaken certificate checks or remove packages to make a test pass. Review local and remote diagnostics for identifying data before sharing. Follow the [acceptance checklist](testing.md).
