// Only the pure decision and argument code is compiled. No handler or launch code.
#define MENU_TEST
#include "menu.cpp"
#include <cstdio>
#include <initializer_list>

namespace {
int checks;
int failures;
void check(bool result, const char* expression, int line) {
    ++checks;
    if (!result) {
        std::fprintf(stderr, "menu_test.cpp:%d failed: %s\n", line, expression);
        ++failures;
    }
}
#define CHECK(expr) check((expr), #expr, __LINE__)

// Model Explorer's UTF-16 CF_HDROP in memory, including the final extra NUL.
Text drop(std::initializer_list<View> files, DWORD offset = sizeof(DROPFILES), BOOL wide = TRUE) {
    DROPFILES header{};
    header.pFiles = offset;
    header.fWide = wide;
    Text data(sizeof(header) / sizeof(wchar_t), 0);
    memcpy(data.data(), &header, sizeof(header));
    for (auto file : files) { data.append(file); data += L'\0'; }
    data += L'\0';
    return data;
}
View picked(const Text& data) { return onePath(data.data(), data.size() * sizeof(wchar_t)); }

void selections() {
    constexpr View file = LR"(C:\Игры 😀\пример.exe)";
    constexpr View folder = LR"(C:\Apps\sample)";
    CHECK(picked(drop({file})) == file);
    CHECK(picked(drop({folder})) == folder);
    CHECK(picked(drop({})).empty());
    CHECK(picked(drop({file, file})).empty());
    CHECK(picked(drop({file, folder})).empty());
    CHECK(picked(drop({folder, file})).empty());
    CHECK(picked(drop({file, folder, file})).empty());
    CHECK(picked(drop({file}, 0)).empty());
    CHECK(picked(drop({file}, sizeof(DROPFILES) + 1)).empty());
    CHECK(picked(drop({file}, MAXDWORD)).empty());
    CHECK(picked(drop({file}, sizeof(DROPFILES), FALSE)).empty());
    CHECK(onePath(nullptr, sizeof(DROPFILES)).empty());
    auto packet = drop({file});
    for (size_t len = 0; len < packet.size() * sizeof(wchar_t); ++len) {
        CHECK(onePath(packet.data(), len).empty());
    }
    CHECK(picked(drop({Text(commandLimit, L'x')})).empty());
    CHECK(picked(drop({L"relative.exe"})).empty());
    CHECK(picked(drop({L"C:\\bad\"file.exe"})).empty());
    CHECK(picked(drop({Text(L"C:\\bad") + wchar_t{0xd801}})).empty());
    CHECK(picked(drop({Text(L"C:\\bad") + wchar_t{0xdc01}})).empty());
}

void visibility() {
    Selection target;
    CHECK(!target.beginQuery(1, 100, CMF_NORMAL));
    target.path = LR"(C:\x.exe)";
    CHECK(!target.consume(8));
    CHECK(!target.beginQuery(5, 4, CMF_NORMAL));
    for (UINT flags : {CMF_NORMAL, CMF_ITEMMENU, CMF_EXTENDEDVERBS, CMF_EXPLORE | CMF_ITEMMENU}) {
        CHECK(target.beginQuery(1, 1, flags));
        target.offered = 8;
        CHECK(target.consume(8));
        CHECK(!target.consume(8));
        for (auto blocked : {CMF_VERBSONLY, CMF_DEFAULTONLY, CMF_NOVERBS}) {
            target.offered = 8;
            CHECK(!target.beginQuery(1, 100, flags | blocked));
            CHECK(!target.consume(8));
        }
    }
    target.offered = 8;
    CHECK(!target.consume(0)); // Off, removed, inaccessible or inconsistent.
    target.offered = 8;
    CHECK(!target.consume(9)); // Reinstalled while a menu was open.
    target.offered = 8;
    target = {}; // Reinitialization invalidates a previous selection.
    CHECK(!target.consume(8));
    CHECK(!target.beginQuery(1, 2, CMF_NORMAL));
    CHECK(ordinaryLevel(0, SECURITY_MANDATORY_MEDIUM_RID));
    CHECK(!ordinaryLevel(1, SECURITY_MANDATORY_MEDIUM_RID));
    CHECK(!ordinaryLevel(0, SECURITY_MANDATORY_LOW_RID));
    CHECK(!ordinaryLevel(0, SECURITY_MANDATORY_HIGH_RID));
    CHECK(!ordinaryLevel(0, SECURITY_MANDATORY_SYSTEM_RID));
}

void commands() {
    CMINVOKECOMMANDINFOEX info{};
    auto* basic = reinterpret_cast<CMINVOKECOMMANDINFO*>(&info);
    CHECK(!ourVerb(nullptr));
    CHECK(!ourVerb(basic));
    info.cbSize = sizeof(*basic);
    CHECK(ourVerb(basic)); // Numeric offset zero.
    info.lpVerb = MAKEINTRESOURCEA(1);
    CHECK(!ourVerb(basic));
    info.lpVerb = "open";
    CHECK(!ourVerb(basic));
    info.lpVerb = "Uniinstaller";
    CHECK(ourVerb(basic));
    info.fMask = CMIC_MASK_UNICODE;
    CHECK(!ourVerb(basic));
    info.cbSize = sizeof(info);
    info.lpVerbW = MAKEINTRESOURCEW(3);
    CHECK(!ourVerb(basic));
    info.lpVerbW = L"runas";
    CHECK(!ourVerb(basic));
    info.lpVerbW = L"UNIINSTALLER";
    CHECK(ourVerb(basic));
    info.lpVerb = nullptr;
    CHECK(ourVerb(basic));
    info.lpVerbW = nullptr;
    CHECK(ourVerb(basic));
}

void arguments() {
    constexpr View module = LR"(C:\С локалью\UninstallerMenu.dll)";
    constexpr View program = LR"(C:\С локалью\uniinstaller.exe)";
    Launch plan;
    for (auto path : {LR"(C:\)", LR"(D:\x.exe)", LR"(C:\a b 😀\Пример №2\)", LR"(C:\Apps\%1 & !# ^\--helper.exe)",
                      LR"(\\server\share\)", LR"(\\server\share\a b)", LR"(\\?\C:\Длинный путь\файл.exe)",
                      LR"(\\?\UNC\server\share\folder)"}) {
        CHECK(makeLaunch(module, path, plan));
        CHECK(plan.folder == LR"(C:\С локалью\)");
        CHECK(plan.program == program);
        int count = 0;
        // The Windows argument parser only splits a string. No file is touched.
        auto** args = CommandLineToArgvW(plan.command.c_str(), &count);
        CHECK(args && count == 3 && args[0] == program && View(args[1]) == L"--open-path" && View(args[2]) == path);
        if (args) LocalFree(args);
    }
    CHECK(makeLaunch(LR"(C:\PROGRA~1\UNINSTALLERMENU.DLL)", LR"(D:\)", plan));
    CHECK(plan.command == L"\"C:\\PROGRA~1\\uniinstaller.exe\" --open-path \"D:\\\\\"");
    for (auto path : {L"", L"x.exe", L"C:foo", L"\\file", LR"(C:/file)", LR"(C:\bad\..\x)", LR"(C:\a\\b)",
                      LR"(\\server\)", LR"(\\?\GLOBALROOT\Device\foo)", LR"(\\.\pipe\x)", LR"(C:\x:stream)",
                      LR"(C:\x" --helper "y)", L"C:\\x\ny", L" --open-path"}) {
        CHECK(!makeLaunch(module, path, plan));
        CHECK(plan.command.empty());
    }
    for (auto dll : {L"", L"UninstallerMenu.dll", LR"(\\server\share\UninstallerMenu.dll)",
                     LR"(C:\UninstallerMenu.dll.old)", LR"(C:\other.dll)", LR"(C:\bad"\UninstallerMenu.dll)"}) {
        CHECK(!makeLaunch(dll, LR"(C:\x.exe)", plan));
    }
    Text path = LR"(C:\x)";
    CHECK(makeLaunch(module, path, plan));
    path.append(commandLimit - 1 - plan.command.size(), L'я');
    CHECK(makeLaunch(module, path, plan));
    CHECK(plan.command.size() + 1 == commandLimit);
    CHECK(!makeLaunch(module, path + L'x', plan));
    path.back() = L'\\'; // Requires an extra escape character.
    CHECK(!makeLaunch(module, path, plan));
}
}

int main() {
    selections();
    visibility();
    commands();
    arguments();
    std::printf("Explorer menu: %d checks, %d failures\n", checks, failures);
    return failures ? 1 : 0;
}
