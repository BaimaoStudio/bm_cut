"""A real, local Win32 Edit control for paste-back QA. No input is synthesized."""
import ctypes as c
from ctypes import wintypes as w
import json
from pathlib import Path
import sys

u,k,g=c.windll.user32,c.windll.kernel32,c.windll.gdi32
u.SetProcessDPIAware()
PROC=c.WINFUNCTYPE(c.c_ssize_t,w.HWND,w.UINT,w.WPARAM,w.LPARAM)
class WNDCLASS(c.Structure):
    _fields_=[('style',w.UINT),('proc',PROC),('class_extra',c.c_int),('window_extra',c.c_int),('instance',w.HINSTANCE),('icon',w.HICON),('cursor',w.HANDLE),('brush',w.HBRUSH),('menu',w.LPCWSTR),('name',w.LPCWSTR)]
class MSG(c.Structure):
    _fields_=[('hwnd',w.HWND),('message',w.UINT),('wParam',w.WPARAM),('lParam',w.LPARAM),('time',w.DWORD),('pt',w.POINT),('private',w.DWORD)]
u.CreateWindowExW.argtypes=[w.DWORD,w.LPCWSTR,w.LPCWSTR,w.DWORD,c.c_int,c.c_int,c.c_int,c.c_int,w.HWND,w.HMENU,w.HINSTANCE,c.c_void_p]
u.CreateWindowExW.restype=w.HWND
u.DefWindowProcW.argtypes=[w.HWND,w.UINT,w.WPARAM,w.LPARAM];u.DefWindowProcW.restype=c.c_ssize_t
u.SendMessageW.argtypes=[w.HWND,w.UINT,w.WPARAM,w.LPARAM];u.SendMessageW.restype=c.c_ssize_t
u.SetFocus.argtypes=[w.HWND];u.SetFocus.restype=w.HWND
u.GetWindowTextLengthW.argtypes=[w.HWND]
u.GetWindowTextW.argtypes=[w.HWND,w.LPWSTR,c.c_int]
u.MoveWindow.argtypes=[w.HWND,c.c_int,c.c_int,c.c_int,c.c_int,w.BOOL]
k.GetModuleHandleW.restype=w.HINSTANCE
edit=None
output=Path(sys.argv[1])
@PROC
def procedure(hwnd,message,wp,lp):
    if message==0x0007 and edit:u.SetFocus(edit)
    if message==0x0005 and edit:u.MoveWindow(edit,20,65,max(100,(lp&65535)-40),max(90,(lp>>16)-90),True)
    if message==0x0113 and edit:
        buffer=c.create_unicode_buffer(u.GetWindowTextLengthW(edit)+1);u.GetWindowTextW(edit,buffer,len(buffer))
        output.write_text(json.dumps({'text':buffer.value},ensure_ascii=False),encoding='utf-8')
    if message==0x0002:u.PostQuitMessage(0);return 0
    return u.DefWindowProcW(hwnd,message,wp,lp)
instance=k.GetModuleHandleW(None)
kind=WNDCLASS(0,procedure,0,0,instance,None,None,6,None,'ShelfPasteQaEditor')
u.RegisterClassW(c.byref(kind))
window=u.CreateWindowExW(0,'ShelfPasteQaEditor','Shelf paste editor',0x10CF0000,80,480,1050,490,None,None,instance,None)
u.CreateWindowExW(0,'STATIC','Local paste-back test. This window sends no data.',0x50000000,20,20,980,30,window,None,instance,None)
edit=u.CreateWindowExW(0,'EDIT','',0x50B010C4,20,65,990,330,window,None,instance,None)
u.SendMessageW(edit,0x30,g.GetStockObject(17),1)
u.ShowWindow(window,5);u.SetFocus(edit);u.SetTimer(window,1,100,None)
message=MSG()
while u.GetMessageW(c.byref(message),None,0,0)>0:
    u.TranslateMessage(c.byref(message));u.DispatchMessageW(c.byref(message))
