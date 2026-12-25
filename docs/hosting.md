# Run an installed Haven server

[Haven Native](../README.md) / [Feature guides](../README.md#feature-guides)

**Settings → Local hosting** can start one configured copy of [Haven](https://github.com/ancsemi/Haven) on this computer. You can use it before signing in.

## Before starting

Install a compatible Node.js version and follow the Haven server’s own setup instructions, including dependencies and configuration. Use a trusted installation. Starting it runs its server code and dependencies with your account’s access. The client requests a loopback address. Review the server configuration too, since it can enable additional network services.

## Start and connect

1. Choose **Find installed server** to check common installation folders, or **Choose folder…** to select the directory containing `package.json` and `server.js`.
2. Check the installation, Node.js path and port. The default port is 3000. Choose an unused port between 1024 and 65535.
3. Confirm that you trust this installation and its configuration, then select **Start local server**. An installation that changes during review must be checked again.
4. Wait for **Local server running**. **Connect to server…** opens **Add server** with the address filled in. Review it and choose **Add server** or **Switch server**. You can also use **Copy local address**.

## Stop or troubleshoot

- **Stop server…** asks for confirmation and disconnects anyone using that server. Haven Native only stops the child process that it started.
- Minimising to the tray keeps the server running. Quitting Haven Native stops it. Signing out of a chat account is separate.
- **Port open · check the address** means the local HTTP health check failed. For an installation that requires TLS, use **Add server** with its configured HTTPS address.
- **Process running · port not ready** means the server has not begun listening at the requested address. Haven Native keeps checking during slow starts. Check its configuration before starting another copy. If the port is occupied, choose a different port or close the existing server yourself.
- **Forget folder** clears the choice in Haven Native. It leaves the installation and data on disk.

[Manage server settings](administration.md) · [Add an account](account.md)
