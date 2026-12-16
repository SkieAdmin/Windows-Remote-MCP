# Windows Remote MCP

Use Codex or Claude on one Windows PC to inspect and operate the primary display of another Windows PC with its user's permission. Both applications are Rust console programs. Use only on devices you have permission to control.

```text
Device 1                                              Device 2
Codex or Claude <-- MCP stdio --> server.exe <------ client.exe
                                       TCP 29   encrypted WebSocket
                                       UDP 29   discovery
```

The MCP host starts the server and owns its lifetime. Run one MCP host at a time per server address. Clients initiate the connection and need no inbound listener. Several clients can share a server. Each gets a session ID so a command for a disconnected device won't be sent to a replacement.

## Build on Windows x64

Use stable Rust with the MSVC toolchain, Visual Studio C++ build tools and a Windows SDK.

```powershell
cargo build --locked --release
cargo test --locked --release
# Optional integration test with Python 3 and TCP port 29 free
python tests/smoke.py
```

The two programs are in `target\release`. Rust and Python are unnecessary on Device 2.

## Device 1

1. Copy `server.exe` into a private folder, for example `C:\Users\Alice\RemoteMCP`. Open PowerShell in that folder.
2. Generate a fresh key once. Use the IPv4 address of the Ethernet or Wi-Fi adapter that reaches Device 2.

```powershell
.\server.exe keygen .\pair.key
ipconfig
```

3. Transfer a copy of `pair.key` and `client.exe` privately to Device 2. Keep the key out of chats, source control and shared folders. Anyone with the key can impersonate either end. Use one server and key per trust group. Rotate by creating a new key file, replacing the copies on trusted devices and restarting both ends.
4. Configure **one** host below. Replace the example paths and IP with yours. Restart the host or start a new MCP session. Running the server separately will occupy the port.

### Codex

Add to `%USERPROFILE%\.codex\config.toml`.

```toml
[mcp_servers.windows_remote]
command = 'C:\Users\Alice\RemoteMCP\server.exe'
args = ['192.168.1.10', 'C:\Users\Alice\RemoteMCP\pair.key']
```

### Claude Desktop

Merge this entry into `%APPDATA%\Claude\claude_desktop_config.json`. Keep any existing servers.

```json
{
  "mcpServers": {
    "windows_remote": {
      "command": "C:\\Users\\Alice\\RemoteMCP\\server.exe",
      "args": ["192.168.1.10", "C:\\Users\\Alice\\RemoteMCP\\pair.key"]
    }
  }
}
```

### Network

Allow inbound TCP 29 and UDP 29 for the server executable on your trusted Private network, scoped to the local subnet. UDP is used only for discovery. If needed, run these commands from an elevated PowerShell in the server folder.

```powershell
foreach ($protocol in 'TCP','UDP') {
    New-NetFirewallRule -DisplayName "Windows Remote MCP $protocol" -Direction Inbound -Action Allow -Program (Resolve-Path .\server.exe).Path -Profile Private -Protocol $protocol -LocalPort 29 -RemoteAddress LocalSubnet
}
```

Do not forward port 29 on the router. The server checks the selected adapter's IPv4 subnet. The client checks its directly connected subnets. Both accept private IPv4 addresses and loopback for testing. Virtual and VPN adapters with private addresses can also qualify. Select your physical LAN address and use firewall interface restrictions if needed. The programs do not verify the Windows network profile.

## Device 2

Run in an interactive Windows 10 or 11 user session, in the folder containing the client and key.

```powershell
# Discover and connect to the first server that proves it has the key
.\client.exe .\pair.key

# Or skip discovery and specify Device 1
.\client.exe .\pair.key 192.168.1.10
```

Automatic mode broadcasts a discovery packet on private adapters and waits two seconds. If no paired server responds, it prompts for an IPv4 address. Check the displayed address, type `ALLOW` promptly and press Enter. **Press Enter again, Ctrl+C or close the window to stop sharing.** Restart the client to share again after a disconnect. There is no background service or unattended mode.

## Try it

> List connected Windows devices. Tell me the screen size and cursor position on the laptop. Move the pointer to the center, then check its position again. Do not click.

| Tool | Inputs | Result |
| --- | --- | --- |
| list_devices | none | Connected session IDs |
| status | device | Primary width, height and cursor x, y |
| move_mouse | device, x, y | Move to physical pixel coordinates |
| click | device, x, y | Move and single left-click |
| screenshot | device | On-demand primary screen PNG |

The origin is the primary screen's top left. A cursor on another monitor may report coordinates outside the primary screen. Windows may block interaction with elevated windows, secure desktops and locked sessions. Screen capture is limited to 16 million pixels and 23 MiB compressed. MCP hosts may have smaller limits.

Discovery messages are public on the subnet. The WebSocket carries Noise NNpsk0 authenticated encryption with a random 32-byte shared key. The client allows screen capture and mouse actions for the entire approved session. Keep sensitive information off screen and review tool calls. **LAN-only applies to the connection between PCs.** The MCP host may send tool results, including screenshots, to its model provider.

If the client cannot connect, check that the host has started the MCP server, both machines use the same key and subnet, and Wi-Fi client isolation is off. Try manual mode if broadcasts are blocked. If Device 1 changes IP, update the host configuration and restart it.
