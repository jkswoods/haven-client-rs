# Joining and protecting an account

[Haven Native](../README.md) / [Feature guides](../README.md#feature-guides)

## Join a server

Use **+** on the server rail. Enter the server’s HTTPS address or its invitation link. Check the address and invitation before continuing. On a trusted local installation you can use its loopback address. The server decides which options are available.

- **Create account** asks for a username and password, any required registration token or invitation and acceptance of the server’s terms. If the server requires a browser challenge, finish registration on its website.
- **Join as guest** starts a temporary session where allowed. Guests see only the rooms assigned to them. The server can disable voice for guests. Haven Native never saves a guest sign-in. Use a member account for DMs or to join by code.
- **Sign-in help** checks the server’s available options. **Use single sign-on in browser** opens the server’s identity provider. That login stays in the browser. The desktop app currently needs a separate Haven sign-in.

After sign-in, check the invitation in **Join a channel** and select **Join** to use it. Cancelling leaves your other channels unchanged. Switching to another server discards the pending invitation.

If you already have an account, see [installation and sign-in](setup.md) and [unlocking DMs](direct-messages.md).

## Review access

Open **Settings → My account → Account security** on the relevant server. The available controls depend on the server and your account.

- **Signed-in devices** shows active sessions. Network addresses stay hidden until you choose to show them. **Sign out other sessions…** asks for your password. Expect any active call to end and this client to reconnect.
- **Two-factor authentication** lets you set up an authenticator app. Choose **Begin setup**, enter the setup key into your authenticator, then confirm the six-digit code. Save the authenticator backup codes privately. Replacing a set invalidates the previous one.
- **Account recovery codes** are a separate set of one-time codes for a forgotten password. Generate them while you have access, save them somewhere private and confirm when done. Showing a code on a shared screen can expose your account. Sensitive views close or hide when sharing or using Streamer Mode.

## Change a password without losing DMs

If you can still sign in, use **Account security**. A login password can also unlock your encrypted DM key backup. Changing only the login password could leave you unable to read past messages.

1. If required, choose **DM passphrase**. Enter the current backup passphrase or login password and a new, separate passphrase. Store it safely. The client checks the existing backup before saving and verifies the updated backup.
2. Once the backup is independent of the password, or the server confirms there are no keys to protect, use **Login password**. Enter the current password and confirm the new one.
3. When you next sign in, unlock **Encryption** in a DM with your separate passphrase. You may need it on your other devices too.

## Recover or remove an account

**Forgot your password?** At sign-in, open **Sign-in help → Use an account recovery code**. Check the server and username, supply an unused account recovery code and review the reset. **Recovery clears DM keys and two-factor setup. You could permanently lose access to earlier encrypted messages.** For a missing authenticator alone, use an authenticator backup code on the normal sign-in screen.

**Delete my account** is available only for eligible accounts. Finish any call and check uploads and unsent messages first. Read the retention notice and choose whether to request removal of eligible messages. Enter your password and username, review the account and server again, then choose **Delete permanently**. Protected messages, files and moderation records may remain. If confirmation is interrupted, check the outcome before trying another action.

[Profile, activity and linked accounts](settings.md) · [Encrypted DMs](direct-messages.md)
