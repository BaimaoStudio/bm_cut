"""Preserve common Windows clipboard formats around the native smoke test. Never log contents."""
import base64
import ctypes as c
import json
import sys
import time
import struct
from pathlib import Path
sys.stdin.reconfigure(encoding='utf-8',errors='strict')
sys.stdout.reconfigure(encoding='utf-8')
u, k = c.windll.user32, c.windll.kernel32
u.GetClipboardData.restype = c.c_void_p
u.GetClipboardData.argtypes = [c.c_uint]
u.SetClipboardData.restype = c.c_void_p
u.SetClipboardData.argtypes = [c.c_uint, c.c_void_p]
u.CreateWindowExW.restype = c.c_void_p
u.CreateWindowExW.argtypes = [c.c_uint,c.c_wchar_p,c.c_wchar_p,c.c_uint,c.c_int,c.c_int,c.c_int,c.c_int,c.c_void_p,c.c_void_p,c.c_void_p,c.c_void_p]
u.OpenClipboard.argtypes=[c.c_void_p]
u.DestroyWindow.argtypes=[c.c_void_p]
u.RegisterClipboardFormatW.argtypes=[c.c_wchar_p]
k.GlobalLock.restype=c.c_void_p
k.GlobalLock.argtypes=[c.c_void_p]
k.GlobalUnlock.argtypes=[c.c_void_p]
k.GlobalSize.restype=c.c_size_t
k.GlobalSize.argtypes=[c.c_void_p]
k.GlobalAlloc.restype=c.c_void_p
k.GlobalAlloc.argtypes=[c.c_uint,c.c_size_t]
k.GlobalFree.argtypes=[c.c_void_p]
window=u.CreateWindowExW(0,'STATIC','Shelf clipboard test',0,0,0,0,0,c.c_void_p(-3),None,None,None)
for _ in range(50):
    if u.OpenClipboard(window): break
    time.sleep(.02)
else: raise RuntimeError('Clipboard is busy')
try:
    if sys.argv[1]=='snapshot':
        formats={}
        if u.IsClipboardFormatAvailable(8): u.GetClipboardData(17)
        kind=0
        while True:
            kind=u.EnumClipboardFormats(kind)
            if not kind: break
            handle=u.GetClipboardData(kind)
            size=k.GlobalSize(handle) if handle else 0
            if 0<size<=100*1024*1024:
                pointer=k.GlobalLock(handle)
                if pointer:
                    formats[str(kind)]=base64.b64encode(c.string_at(pointer,size)).decode('ascii')
                    k.GlobalUnlock(handle)
        sys.stdout.write(json.dumps(formats))
    elif sys.argv[1] in ('copy-files','copy-png'):
        value=json.load(sys.stdin)
        if sys.argv[1]=='copy-files':
            data=struct.pack('<IiiII',20,0,0,0,1)+('\0'.join(value)+'\0\0').encode('utf-16-le')
            kind=15
        else:
            data=Path(value).read_bytes()
            kind=u.RegisterClipboardFormatW('PNG')
        u.EmptyClipboard()
        handle=k.GlobalAlloc(2,len(data));pointer=k.GlobalLock(handle)
        if not pointer: raise RuntimeError('Clipboard allocation failed')
        c.memmove(pointer,data,len(data));k.GlobalUnlock(handle)
        if not u.SetClipboardData(kind,handle): k.GlobalFree(handle)
    else:
        formats=json.load(sys.stdin)
        u.EmptyClipboard()
        for kind,encoded in formats.items():
            data=base64.b64decode(encoded);handle=k.GlobalAlloc(2,len(data));pointer=k.GlobalLock(handle)
            if not pointer: raise RuntimeError('Clipboard allocation failed')
            c.memmove(pointer,data,len(data));k.GlobalUnlock(handle)
            if not u.SetClipboardData(int(kind),handle): k.GlobalFree(handle)
finally:
    u.CloseClipboard()
    u.DestroyWindow(window)
