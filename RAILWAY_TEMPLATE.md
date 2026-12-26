# Deploy and Host Orca Workspace on Railway

Orca Workspace is a self-hosted remote development environment for trusted personal devices. It packages a persistent Linux workspace, the Orca web client, native Orca desktop/CLI pairing, browser invitations, device revocation, and a strict host-aware gateway into one Railway service.

## About Hosting Orca Workspace

Hosting Orca Workspace on Railway gives you a private cloud development machine with a persistent `/data` volume. The included Rust gateway protects the Orca runtime behind an administrator login, one-time browser invitations, exact origin checks, CSRF tokens, pairing revocation, and WebSocket connection limits. The container starts the official Orca Linux runtime on loopback and never exposes it directly without gateway checks.

## Why Deploy Orca Workspace on Railway

Railway provides the always-on compute, public HTTPS endpoint, persistent volume, health checks, restart policy, and zero-downtime redeploys needed for a personal remote workspace. The template generates a random administrator password during deployment, so each user starts with a unique secret instead of a shared default. You can connect from a browser, the Orca desktop app, or the Orca CLI, then revoke access per device from the control page.

## Common Use Cases

- Keep a persistent development environment available from a laptop, tablet, or phone.
- Run AI coding tools, terminals, compilers, and long-lived development commands in one cloud workspace.
- Move between devices without reinstalling toolchains or losing project state.
- Pair the native Orca desktop app or CLI while still being able to revoke individual devices.
- Use a custom domain when you want a stable personal endpoint.

## Dependencies for Orca Workspace

The service is built from the included Dockerfile. It downloads and verifies the official Orca Linux AppImage, installs the Rust gateway, and includes common development tools such as Git, GitHub CLI, Node.js, Python, Codex CLI, and Claude Code. No model provider account, Git credential, SSH key, or personal repository is included; sign in only after deploying your own instance.

### Deployment Dependencies

The template needs one Railway service, one persistent volume mounted at `/data`, public HTTP networking, and the generated `ORCA_ADMIN_PASSWORD` variable. After deployment, copy that password from the service Variables page, open `/control` on the generated domain, and store the password in your password manager. Anyone invited to the workspace can run commands in the same Linux account, so only authorize devices you trust.
