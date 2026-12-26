/* Make a Windows shortcut (.lnk file) to the app.
   where: 0 = on the Desktop, 1 = in the Start menu, 2 = `name` is the full path of the .lnk file.
   Every text is UTF-16 and ends with a zero. Returns 0 when the shortcut was made. */
#include <windows.h>
#include <shlobj.h>
#include <objbase.h>
#include <stddef.h>
#include <wchar.h>

/* The three COM names needed, written out here so no extra library has to be linked. */
static const GUID FG_CLSID_ShellLink = {0x00021401, 0, 0, {0xC0, 0, 0, 0, 0, 0, 0, 0x46}};
static const GUID FG_IID_IShellLinkW = {0x000214F9, 0, 0, {0xC0, 0, 0, 0, 0, 0, 0, 0x46}};
static const GUID FG_IID_IPersistFile = {0x0000010b, 0, 0, {0xC0, 0, 0, 0, 0, 0, 0, 0x46}};

static int ends_with_zero(const unsigned short *s, size_t n) { return s != NULL && n > 0 && s[n - 1] == 0; }

int fg_shortcut(int where, const unsigned short *name, size_t name_n, const unsigned short *target, size_t target_n,
                const unsigned short *dir, size_t dir_n) {
    if (!ends_with_zero(name, name_n) || !ends_with_zero(target, target_n) || !ends_with_zero(dir, dir_n)) return -1;
    wchar_t path[1024];
    if (where == 2) {
        if (name_n >= 1024) return -2;
        wcscpy(path, (const wchar_t *)name);
    } else {
        wchar_t folder[MAX_PATH];
        if (FAILED(SHGetFolderPathW(NULL, where == 0 ? CSIDL_DESKTOPDIRECTORY : CSIDL_PROGRAMS, NULL, 0, folder))) return -3;
        if (wcslen(folder) + name_n + 8 >= 1024) return -2;
        wcscpy(path, folder);
        wcscat(path, L"\\");
        wcscat(path, (const wchar_t *)name);
        wcscat(path, L".lnk");
    }
    HRESULT com = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    IShellLinkW *link = NULL;
    HRESULT hr = CoCreateInstance(&FG_CLSID_ShellLink, NULL, CLSCTX_INPROC_SERVER, &FG_IID_IShellLinkW, (void **)&link);
    if (SUCCEEDED(hr)) {
        link->lpVtbl->SetPath(link, (const wchar_t *)target);
        link->lpVtbl->SetWorkingDirectory(link, (const wchar_t *)dir);
        link->lpVtbl->SetDescription(link, L"Face Grouper: find and sort the people in your photos");
        IPersistFile *file = NULL;
        hr = link->lpVtbl->QueryInterface(link, &FG_IID_IPersistFile, (void **)&file);
        if (SUCCEEDED(hr)) {
            hr = file->lpVtbl->Save(file, path, TRUE);
            file->lpVtbl->Release(file);
        }
        link->lpVtbl->Release(link);
    }
    if (SUCCEEDED(com)) CoUninitialize();
    return SUCCEEDED(hr) ? 0 : -4;
}
