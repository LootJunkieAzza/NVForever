"""Measure the game window's native message replies from outside its process."""
from __future__ import annotations

import ctypes
import threading
import time
from ctypes import wintypes


class WindowProbe:
    def __init__(self, pid: int):
        self.pid = pid
        self.done = threading.Event()
        self.startup = self.game = self.hung = self.ghosts = self.timeouts = 0
        self.max_no_reply_ms = 0
        self.thread = threading.Thread(target=self._sample, name="Win32 smoke probe")
        self.thread.start()

    def finish(self) -> str:
        self.done.set()
        self.thread.join()
        return (
            f"Win32 responsiveness: startup_samples={self.startup} game_samples={self.game} hung={self.hung} "
            f"ghost_titles={self.ghosts} timeouts={self.timeouts} max_no_reply_ms={self.max_no_reply_ms}\n"
        )

    def _sample(self) -> None:
        user32 = ctypes.WinDLL("user32", use_last_error=True)
        callback = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
        user32.EnumWindows.argtypes = (callback, wintypes.LPARAM)
        user32.GetWindowThreadProcessId.argtypes = (wintypes.HWND, ctypes.POINTER(wintypes.DWORD))
        user32.IsWindowVisible.argtypes = (wintypes.HWND,)
        user32.IsHungAppWindow.argtypes = (wintypes.HWND,)
        user32.GetClassNameW.argtypes = (wintypes.HWND, wintypes.LPWSTR, ctypes.c_int)
        user32.GetWindowTextW.argtypes = (wintypes.HWND, wintypes.LPWSTR, ctypes.c_int)
        user32.SendMessageTimeoutW.argtypes = (
            wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM,
            wintypes.UINT, wintypes.UINT, ctypes.POINTER(ctypes.c_size_t),
        )
        user32.SendMessageTimeoutW.restype = ctypes.c_ssize_t
        windows = []
        unanswered = {}

        @callback
        def find_window(hwnd, _):
            pid = wintypes.DWORD()
            user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
            if pid.value == self.pid and user32.IsWindowVisible(hwnd):
                title = ctypes.create_unicode_buffer(512)
                user32.GetWindowTextW(hwnd, title, len(title))
                window_class = ctypes.create_unicode_buffer(256)
                user32.GetClassNameW(hwnd, window_class, len(window_class))
                splash = window_class.value == "NVForeverStartup"
                if splash or title.value.startswith("NVForever"):
                    windows.append((hwnd, title.value, splash))
            return True

        while not self.done.is_set():
            windows.clear()
            user32.EnumWindows(find_window, 0)
            for hwnd, title, splash in windows:
                if splash:
                    self.startup += 1
                else:
                    self.game += 1
                self.hung += bool(user32.IsHungAppWindow(hwnd))
                self.ghosts += "not responding" in title.casefold()
                at = time.perf_counter()
                result = ctypes.c_size_t()
                replied = user32.SendMessageTimeoutW(hwnd, 0, 0, 0, 0, 80, ctypes.byref(result))
                if not replied:
                    self.timeouts += 1
                    unanswered.setdefault(hwnd, at)
                if hwnd in unanswered:
                    gap = round((time.perf_counter() - unanswered[hwnd]) * 1000)
                    self.max_no_reply_ms = max(self.max_no_reply_ms, gap)
                    if replied:
                        del unanswered[hwnd]
            self.done.wait(0.015)
