# SSH keys

For a newly registered distribution, run `wsl.exe -d Ubuntu-lab` from a regular Windows terminal and finish first-run account setup. For managed Debian, select and verify the SSH component if you want to run a server. Key authorization alone changes neither the service nor firewall rules.

## Authorize a public key

1. Select the instance and open SSH keys. Inspect the account. This starts the selected WSL 2 instance and reads its default user and UID.
2. Confirm the account and choose to create or reuse its key. A new Ed25519 key may be protected with a passphrase. An empty passphrase leaves the private key unencrypted.
3. Confirm the public key fingerprint and authorization. Check the listening service and test the actual connection independently. An unknown listening port can mean that process information was unavailable.

~~~powershell
.\wslctl-cli.exe ssh-keys --distro Ubuntu-lab --json
.\wslctl-cli.exe ssh-keys --distro Ubuntu-lab --apply --yes --json
~~~

The second command writes the public key after explicit authorization. For a new key use the wizard for a passphrase or add `--passphrase-stdin` and supply a single non-empty line through a secure pipe. Use `--root` on both commands only for a separately approved root identity. Server policy can still prohibit root login.

## Protect the key

Keys are separated by WSL registration ID and Linux UID. For a user with UID 1000, the path is `%USERPROFILE%\.ssh\key\wslctl\<GUID>\uid-1000\id_ed25519`. The neighboring `.pub` file is public. Protect the private key, its `binding` record, user profile and any mounted Windows drives. Keep raw CLI output private. Restored disks may contain existing authorized keys.

For `ssh.account`, verify first-run setup and the default login. For `ssh.key` or `ssh.conflict`, preserve the files and check Windows permissions, Linux ownership and permissions on `.ssh` (0700) and `authorized_keys` (0600). Investigate links or unexpected entries before retrying.
