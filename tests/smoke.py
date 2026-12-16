"""Run the release executables over loopback. No screen capture or mouse input."""
import ctypes
import json
from pathlib import Path
import subprocess
import tempfile
import time

BIN = Path(__file__).resolve().parents[1] / "target" / "release"
SERVER = BIN / "server.exe"
CLIENT = BIN / "client.exe"
ui = ctypes.windll.user32


def wait_for(check):
    for _ in range(100):
        value = check()
        if value:
            return value
        time.sleep(0.05)
    raise AssertionError(f"Timed out waiting for {check}")


def window(proc, title):
    def find():
        hwnd = 0
        while True:
            hwnd = ui.FindWindowExW(0, hwnd, "RemoteMcpWindow", title)
            if not hwnd:
                return None
            pid = ctypes.c_ulong()
            ui.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
            if pid.value == proc.pid:
                return hwnd
    return wait_for(find)


def click_button(hwnd, control):
    button = wait_for(lambda: ui.GetDlgItem(hwnd, control))
    assert button
    wait_for(lambda: ui.IsWindowEnabled(button))
    ui.SendMessageW(button, 0xF5, 0, 0)  # BM_CLICK


def restore(hwnd):
    # Exercise our own notification callback with a double-click.
    ui.PostMessageW(hwnd, 0x8001, 1, 0x203)
    wait_for(lambda: ui.IsWindowVisible(hwnd))


def tray_show(proc, hwnd):
    # Open the real popup via our tray callback, then verify the menu commands.
    ui.PostMessageW(hwnd, 0x8001, 1, 0x205)
    def popup():
        menu = 0
        while True:
            menu = ui.FindWindowExW(0, menu, "#32768", None)
            if not menu:
                return None
            pid = ctypes.c_ulong()
            ui.GetWindowThreadProcessId(menu, ctypes.byref(pid))
            if pid.value == proc.pid:
                return menu
    menu = wait_for(popup)
    handle = ui.SendMessageW(menu, 0x1E1, 0, 0)  # MN_GETHMENU
    assert [ui.GetMenuItemID(handle, i) for i in range(3)] == [102, 100, 104]
    ui.SendMessageW(hwnd, 0x1F, 0, 0)  # WM_CANCELMODE
    wait_for(lambda: not ui.IsWindow(menu))
    # Exercise the same Show command after dismissing the modal menu.
    ui.PostMessageW(hwnd, 0x111, 102, 0)
    wait_for(lambda: ui.IsWindowVisible(hwnd))


def rpc(server, method, **params):
    request = dict(jsonrpc="2.0", id=1, method=method, params=params)
    server.stdin.write(json.dumps(request) + "\n")
    server.stdin.flush()
    result = json.loads(server.stdout.readline())
    assert result["id"] == 1
    return result["result"]


def smoke():
    with tempfile.TemporaryDirectory() as folder:
        key = Path(folder) / "test.key"
        proc = dict(stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        with subprocess.Popen([SERVER], **proc) as setup:
            try:
                hwnd = window(setup, "Windows Remote MCP - Setup")
                wait_for(lambda: ui.IsWindowVisible(hwnd))
                assert ui.SendMessageW(ui.GetDlgItem(hwnd, 4), 0x0C, 0, str(key))
                click_button(hwnd, 5)
                wait_for(key.exists)
                click_button(hwnd, 104)
                assert setup.wait(timeout=5) == 0
            finally:
                if setup.poll() is None:
                    setup.kill()
        with subprocess.Popen([SERVER, "127.0.0.1", key], **proc) as server:
            try:
                init = rpc(server, "initialize", protocolVersion="2025-06-18")
                assert "tools" in init["capabilities"]
                restore(window(server, "Windows Remote MCP - Server"))
                tools = rpc(server, "tools/list")["tools"]
                assert {t["name"] for t in tools} == {
                    "list_devices", "status", "move_mouse", "click", "screenshot"
                }
                with subprocess.Popen([CLIENT, key, "127.0.0.1"], **proc) as client:
                    try:
                        hwnd = window(client, "Windows Remote MCP - Client")
                        click_button(hwnd, 12)
                        click_button(hwnd, 13)
                        banner = window(client, "Remote sharing")
                        wait_for(lambda: ui.IsWindowVisible(banner))
                        ui.PostMessageW(hwnd, 0x10, 0, 0)  # WM_CLOSE
                        wait_for(lambda: not ui.IsWindowVisible(hwnd))
                        assert ui.IsWindowVisible(banner)
                        tray_show(client, hwnd)
                        for _ in range(50):
                            result = rpc(server, "tools/call", name="list_devices")
                            ids = json.loads(result["content"][0]["text"])
                            if ids:
                                break
                            time.sleep(0.1)
                        assert len(ids) == 1
                        result = rpc(server, "tools/call", name="status", arguments={"device": ids[0]})
                        assert json.loads(result["content"][0]["text"])["width"] > 0
                        result = rpc(server, "tools/call", name="move_mouse",
                                     arguments={"device": ids[0], "x": -1, "y": 0})
                        assert result["isError"] and "Outside" in result["content"][0]["text"]
                        click_button(banner, 100)
                        wait_for(lambda: not ui.IsWindowVisible(banner))
                        click_button(hwnd, 104)
                        assert client.wait(timeout=5) == 0
                    finally:
                        if client.poll() is None:
                            client.kill()
            finally:
                server.stdin.close()
                server.wait(timeout=5)
    print("Loopback smoke test passed")


if __name__ == "__main__":
    smoke()
