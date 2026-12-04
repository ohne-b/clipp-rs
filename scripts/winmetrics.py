"""Process and WDDM counters via the Windows SDK APIs. No third-party Python packages."""
import ctypes as c
from ctypes import wintypes as w
import os
import time

k = c.WinDLL("kernel32", use_last_error=True)
pdh = c.WinDLL("pdh")
psapi = c.WinDLL("psapi")
k.CreateToolhelp32Snapshot.restype = w.HANDLE
k.OpenProcess.restype = w.HANDLE
k.CloseHandle.argtypes = [w.HANDLE]
k.GetProcessTimes.argtypes = [w.HANDLE] + [c.POINTER(w.FILETIME)] * 4
psapi.GetProcessMemoryInfo.argtypes = [w.HANDLE, c.c_void_p, w.DWORD]
class Proc(c.Structure):
    _fields_ = [("size", w.DWORD), ("usage", w.DWORD), ("pid", w.DWORD), ("heap", c.c_size_t),
                ("mod", w.DWORD), ("threads", w.DWORD), ("parent", w.DWORD), ("priority", w.LONG),
                ("flags", w.DWORD), ("name", w.WCHAR * 260)]
class Memory(c.Structure):
    _fields_ = [("cb", w.DWORD), ("faults", w.DWORD)] + [(n,c.c_size_t) for n in
                "peak_ws ws peak_page page peak_nonpage nonpage pagefile peak_pagefile commit private_ws shared_commit".split()]
def processes():
    snap = k.CreateToolhelp32Snapshot(2, 0)
    entry = Proc()
    entry.size = c.sizeof(entry)
    result = {}
    ok = k.Process32FirstW(w.HANDLE(snap), c.byref(entry))
    while ok:
        result[entry.pid] = (entry.parent, entry.name.lower())
        ok = k.Process32NextW(w.HANDLE(snap), c.byref(entry))
    k.CloseHandle(snap)
    return result
def descendants(pid, procs):
    result = {pid}
    while True:
        grown = result | {i for i,(parent,_) in procs.items() if parent in result}
        if grown == result:
            return grown
        result = grown

class Number(c.Union):
    _fields_ = [("value",c.c_double),("raw",c.c_int64)]
class CounterValue(c.Structure):
    _fields_ = [("status",w.DWORD),("number", Number)]
class Item(c.Structure):
    _fields_ = [("name",w.LPWSTR),("value",CounterValue)]
class Counters:
    def __init__(self):
        self.previous = {}
        self.query, self.counter = w.HANDLE(), w.HANDLE()
        status = pdh.PdhOpenQueryW(None, 0, c.byref(self.query))
        if not status:
            status = pdh.PdhAddEnglishCounterW(self.query, r"\GPU Engine(*)\Utilization Percentage", 0, c.byref(self.counter))
        self.gpu_error = status
        if not status:
            pdh.PdhCollectQueryData(self.query)
    def close(self):
        if self.query:
            pdh.PdhCloseQuery(self.query)
    def gpu(self, pids):
        if self.gpu_error or pdh.PdhCollectQueryData(self.query):
            return None
        size, count = w.DWORD(), w.DWORD()
        fmt = 0x200
        pdh.PdhGetFormattedCounterArrayW(self.counter, fmt, c.byref(size), c.byref(count), None)
        if not size.value:
            return None
        buf = c.create_string_buffer(size.value)
        if pdh.PdhGetFormattedCounterArrayW(self.counter, fmt, c.byref(size), c.byref(count), buf):
            return None
        values = {i:{} for i in pids}
        for item in c.cast(buf, c.POINTER(Item))[:count.value]:
            fields = item.name.split("_")
            if len(fields) > 2 and fields[0] == "pid" and fields[1].isdigit():
                pid = int(fields[1])
                if pid in values and item.value.status in (0,1):
                    typ = item.name.split("engtype_")[-1].split("#")[0]
                    values[pid][typ] = values[pid].get(typ,0) + round(item.value.number.value,3)
        return values
    def sample(self, pid):
        procs = processes()
        ids = descendants(pid, procs)
        gpu = self.gpu(ids)
        rows = []
        for i in sorted(ids):
            h = k.OpenProcess(0x0400|0x0010, 0, i)
            if not h:
                continue
            try:
                mem = Memory()
                mem.cb = c.sizeof(mem)
                if not psapi.GetProcessMemoryInfo(h, c.byref(mem), mem.cb):
                    raise c.WinError(c.get_last_error())
                ft = [w.FILETIME() for _ in range(4)]
                if not k.GetProcessTimes(h, *(c.byref(x) for x in ft)):
                    continue
                ticks = sum(t.dwLowDateTime + (t.dwHighDateTime << 32) for t in ft[2:])
                now = time.perf_counter()
                prev = self.previous.get(i)
                cpu = round((ticks-prev[1])*1e-5/(now-prev[0])/os.cpu_count(),3) if prev else None
                self.previous[i] = (now, ticks)
                rows.append(dict(pid=i,name=procs.get(i,(0,""))[1],cpu_machine_pct=cpu,
                                 commit_mib=round(mem.commit/1048576,3),private_ws_mib=round(mem.private_ws/1048576,3),
                                 gpu_pct=None if gpu is None else gpu.get(i)))
            finally:
                k.CloseHandle(h)
        return rows
