# Security Policy

## Reporting a Vulnerability

If you discover a security vulnerability—such as command/directive injection in SPICE/script handling, zip-slip / archive parsing flaws, secret-handling leaks, or control-channel authentication bypasses—**please do not open a public GitHub issue**.

Instead, report it privately via **GitHub Security Advisories** ("Report a vulnerability" under the repository's *Security* tab) with:

- A clear description of the vulnerability and affected component (`crates/sim`, `crates/netlist`, `crates/mcp`, desktop, or web).
- Minimal reproduction steps or a proof-of-concept file/payload.
- Affected version or commit hash.

We aim to acknowledge reports within 72 hours and coordinate a fix before public disclosure.

## Threat Model Highlights

- **Untrusted Schematics & External Models:** Schematic text, `.model`/`.subckt` imports, and downloaded PDK archives are treated as untrusted input. Shell escapes, unsafe `.spiceinit` / `.control` directives, path traversals, and zip bombs are rejected in `lunarschem-sim` and `lunarschem-netlist`.
- **Loopback Control Channel:** The desktop control server binds strictly to localhost (`127.0.0.1`) with a per-session secret token and never accepts network connections from outside the machine.
- **API Keys:** Optional assistant credentials are stored in the host operating system keychain on Desktop or kept ephemeral in Web memory.
