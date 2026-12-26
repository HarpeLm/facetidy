/* The one piece of C in the app: ask Windows to move files to the Recycle Bin.
   `list` holds the paths one after another, each ended by a zero, the whole list by one more zero. */
#include <windows.h>
#include <shellapi.h>
#include <objbase.h>
#include <stddef.h>

int fg_recycle(const unsigned short *list, size_t n) {
    if (list == NULL || n < 2) return -1;
    HRESULT com = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    SHFILEOPSTRUCTW op;
    ZeroMemory(&op, sizeof op);
    op.wFunc = FO_DELETE;
    op.pFrom = (PCZZWSTR)list;
    /* no window, no question, no error box; "allow undo" is what sends files to the bin */
    /* FOF_WANTNUKEWARNING: on a drive without a Recycle Bin, Windows asks before deleting for good instead of doing it silently */
    op.fFlags = FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI | FOF_WANTNUKEWARNING;
    int r = SHFileOperationW(&op);
    if (SUCCEEDED(com)) CoUninitialize();
    return r;
}
