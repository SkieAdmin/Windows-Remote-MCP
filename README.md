# Windows Remote MCP

Use Codex or Claude on one Windows PC to inspect and operate the primary display of another Windows PC with its user's permission. Both applications are native Rust Windows programs with a GUI and system tray controls. Use only on devices you have permission to control.

```text
Device 1                                              Device 2
Codex or Claude <-- MCP stdio --> server.exe <------ client.exe
                                       TCP 29   encrypted WebSocket
                                       UDP 29   discovery
```

The MCP host starts the server and owns its lifetime. Run one MCP host at a time per server address. Clients initiate the connection and need no inbound listener. Several clients can share a server. Each gets a session ID so a command for a disconnected device won't be sent to a replacement.

## Window and tray controls

Both apps run without a console. Look in the notification area beside the clock, including the **^** overflow menu. Hover over the icon to see the app name.

| Action | What happens |
| --- | --- |
| Minimize, click X or choose **Hide to tray** | The main window disappears from the taskbar. An active connection stays open. |
| Right-click the tray icon and choose **Show** | Restores the window. Double-clicking the icon also works. |
| Choose **Stop sharing** on the client | Disconnects the current session. The app stays open so you can connect again. |
| Choose **Exit** in the window or tray menu | Closes that program. Exiting the listening server disconnects all clients. |

**Hiding the client keeps sharing active.** During sharing, the tray icon changes to a warning symbol and an always-on-top stop button stays on screen. Click it to stop sharing even with the client window hidden. If Windows cannot create a tray icon, the window remains available and closing it exits.

## Build on Windows x64

If you have the ZIP, extract it and skip to Device 1. Neither PC needs Rust to run the compiled applications.

To compile from source, install stable Rust for x86_64-pc-windows-msvc using [rustup](https://rustup.rs/) and the Visual Studio **Desktop development with C++** workload with a Windows SDK. Open PowerShell in this repository. Close running copies of the executables in the build directory first.

```powershell
.\build.ps1
```

The script builds both binaries, runs Rust tests and creates `target\Windows-Remote-MCP-x64.zip` with the executables, README and license. It uses Cargo on PATH or the workspace-local toolchain if present. Pairing keys are excluded.

For a manual build, Cargo automatically compiles `src/bin/server.rs` and `src/bin/client.rs` as separate programs and links shared code from `src/lib.rs`.

```powershell
cargo build --locked --release
cargo test --locked --release
# Optional GUI smoke test with Python 3, a desktop session and TCP port 29 free
python tests/smoke.py
```

The two programs are in `target\release`. Rust and Python are unnecessary on Device 2.

## Device 1

1. Copy `server.exe` into a private writable folder such as `C:\Users\Alice\RemoteMCP`. Double-click it to open **Set up this server**. This setup window does not listen on port 29.
2. Check the key path and click **Create pairing key** once. The default is `pair.key` beside the executable. Existing files are protected against overwriting. Note your physical LAN address from the list. Use `ipconfig` to identify the Wi-Fi or Ethernet adapter if several addresses appear. Exit setup when finished.
3. Transfer a copy of `pair.key` and `client.exe` privately to Device 2. Keep the key out of chats, source control and shared folders. Anyone with the key can impersonate either end. Use one server and key per trust group. Rotate by creating a new key file, replacing the copies on trusted devices and restarting both ends.
4. Configure **one** host below. Replace the example paths and IP with yours. Restart the host or start a new MCP session. The host starts the listening server in the tray and communicates over standard input and output. Choose **Show** on its tray menu to see the listening IP, connection count and first six device IDs. Use `list_devices` for the full list. Closing the MCP session stops this server.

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

1. Put `pair.key` beside `client.exe` on Windows 10 or 11. Double-click **client.exe** to open **Share this PC**. Edit the key path if needed.
2. Leave **Server IPv4** blank for automatic discovery and click **Connect**. Discovery broadcasts on private adapters for two seconds and tries the responding servers until one authenticates. To skip discovery or retry manually, enter the server IPv4 address and click **Connect**.
3. Verify the displayed server IP and click **Allow sharing** within 20 seconds to grant screen capture and mouse control. If the prompt expires, connect again. There is no unattended mode.
4. Use **Hide to tray** to put the window away. Use **Stop sharing** to disconnect. Reconnect from the same window for another session.

Optional command-line arguments prefill the GUI. You still approve each session locally.

```powershell
.\client.exe .\pair.key
.\client.exe .\pair.key 192.168.1.10
```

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
