// Lab fake Steam (never shipped, never run on the host; docs/launchers.md). One program, three modes:
//   -install                  lays out C:\LabSteam (the root library, game 4343 as a control, the account folders) and C:\LabLib2 (game 4242, the
//                             game under test) and the Uninstall keys, then exits; it copies itself to C:\LabSteam\steam.exe
//   -client                   stays resident as Steam's own process and watches C:\LabSteam\request
//   steam://uninstall/<id>    with a client running: writes the request and exits at once (the hand-off); with none: becomes the client
//                             itself (the cold start)
// The client removes a game 5 s after the request, in the shape measured on a real Steam: the game's files except a user's own file, then the
// appmanifest, then the values of its Uninstall key (the key stays). Shader cache, Workshop files and the account folders stay. A window
// program without a console. Keep this file ASCII-only and C# 5 (Windows PowerShell 5.1 compiles it).
using System;
using System.IO;
using System.Threading;
using Microsoft.Win32;

public static class FakeSteam
{
    const string Root = @"C:\LabSteam";
    const string Lib2 = @"C:\LabLib2";
    const string MutexName = "LabFakeSteamClient";
    const string UninstallKey = @"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Steam App ";
    const string IconTest = "0123456789abcdef0123456789abcdef01234567";
    const string IconControl = "89abcdef0123456789abcdef0123456789abcdef";

    static void Put(string path, string text)
    {
        Directory.CreateDirectory(Path.GetDirectoryName(path));
        File.WriteAllText(path, text);
    }

    static string Acf(string id, string dir)
    {
        return "\"AppState\"\n{\n\t\"appid\"\t\t\"" + id + "\"\n\t\"installdir\"\t\t\"" + dir + "\"\n\t\"StateFlags\"\t\t\"4\"\n}\n";
    }

    // One game: its library files, its icon, its account folder and its Uninstall key.
    static void Game(string library, string id, string dir, string name, string icon)
    {
        string apps = Path.Combine(library, "steamapps");
        Put(Path.Combine(apps, "appmanifest_" + id + ".acf"), Acf(id, dir));
        Put(Path.Combine(apps, @"common\" + dir + @"\game.exe"), "MZ fake");
        Put(Path.Combine(apps, @"common\" + dir + @"\data\level1.pak"), "pak");
        Put(Path.Combine(apps, @"common\" + dir + @"\ReShade.log"), "a mod the user added");
        Put(Path.Combine(apps, @"shadercache\" + id + @"\cache.bin"), "cache");
        Put(Path.Combine(apps, @"workshop\content\" + id + @"\1\item.bin"), "item");
        Put(Path.Combine(apps, @"workshop\appworkshop_" + id + ".acf"), "\"AppWorkshop\"\n{\n}\n");
        string ico = Path.Combine(Root, @"steam\games\" + icon + ".ico");
        Put(ico, "ico");
        Put(Path.Combine(Root, @"userdata\12345\" + id + @"\remote\save.dat"), "cloud save");
        using (RegistryKey hklm = RegistryKey.OpenBaseKey(RegistryHive.LocalMachine, RegistryView.Registry64))
        using (RegistryKey k = hklm.CreateSubKey(UninstallKey + id))
        {
            k.SetValue("DisplayName", name);
            k.SetValue("Publisher", "Lab Studio");
            k.SetValue("DisplayIcon", ico);
            k.SetValue("UninstallString", "\"" + Path.Combine(Root, "steam.exe") + "\" steam://uninstall/" + id);
            k.SetValue("NoModify", 1, RegistryValueKind.DWord);
            k.SetValue("NoRepair", 1, RegistryValueKind.DWord);
        }
    }

    static void Install()
    {
        Directory.CreateDirectory(Root);
        File.Copy(System.Reflection.Assembly.GetExecutingAssembly().Location, Path.Combine(Root, "steam.exe"), true);
        string esc1 = Root.Replace(@"\", @"\\"), esc2 = Lib2.Replace(@"\", @"\\");
        Put(Path.Combine(Root, @"steamapps\libraryfolders.vdf"),
            "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"" + esc1 + "\"\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"" + esc2 + "\"\n\t}\n}\n");
        Game(Lib2, "4242", "Lab Game", "Lab Game", IconTest);
        Game(Root, "4343", "Lab Control Game", "Lab Control Game", IconControl);
        // another account's folder and the user's own saves outside Steam: report only for the product
        Put(Path.Combine(Root, @"userdata\777\4242\save.dat"), "another account");
        Put(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.MyDocuments), @"My Games\Lab Game\save.sav"), "save");
        Directory.CreateDirectory(Path.Combine(Root, "request"));
        using (RegistryKey hkcu = RegistryKey.OpenBaseKey(RegistryHive.CurrentUser, RegistryView.Registry64))
        using (RegistryKey k = hkcu.CreateSubKey(@"Software\Valve\Steam\ActiveProcess"))
        {
            k.SetValue("ActiveUser", 12345, RegistryValueKind.DWord);
        }
    }

    // What Steam does after the request: files (a user's own file stays), the manifest, the values of the key.
    static void Remove(string id)
    {
        if (id != "4242") return;
        Thread.Sleep(5000);
        string game = Path.Combine(Lib2, @"steamapps\common\Lab Game");
        string keep = Path.Combine(game, "ReShade.log");
        foreach (string f in Directory.GetFiles(game, "*", SearchOption.AllDirectories))
            if (!string.Equals(f, keep, StringComparison.OrdinalIgnoreCase)) File.Delete(f);
        foreach (string d in Directory.GetDirectories(game, "*", SearchOption.AllDirectories))
            try { Directory.Delete(d, true); } catch (IOException) { }
        File.Delete(Path.Combine(Lib2, @"steamapps\appmanifest_4242.acf"));
        using (RegistryKey hklm = RegistryKey.OpenBaseKey(RegistryHive.LocalMachine, RegistryView.Registry64))
        using (RegistryKey k = hklm.OpenSubKey(UninstallKey + id, true))
        {
            if (k != null) foreach (string n in k.GetValueNames()) k.DeleteValue(n);
        }
    }

    static void Client(string first)
    {
        bool created;
        using (Mutex m = new Mutex(true, MutexName, out created))
        {
            if (!created) return;
            string req = Path.Combine(Root, "request");
            Directory.CreateDirectory(req);
            File.WriteAllText(Path.Combine(Root, "client.ready"), "ok");
            if (first != null) Remove(first);
            while (true)
            {
                foreach (string f in Directory.GetFiles(req))
                {
                    string id = Path.GetFileNameWithoutExtension(f);
                    File.Delete(f);
                    Remove(id);
                }
                Thread.Sleep(300);
            }
        }
    }

    public static int Main(string[] args)
    {
        if (args.Length == 0) return 1;
        if (args[0] == "-install") { Install(); return 0; }
        if (args[0] == "-client") { Client(null); return 0; }
        const string uri = "steam://uninstall/";
        if (args[0].StartsWith(uri, StringComparison.OrdinalIgnoreCase))
        {
            string id = args[0].Substring(uri.Length);
            Mutex existing;
            if (Mutex.TryOpenExisting(MutexName, out existing))
            {
                existing.Dispose();
                Put(Path.Combine(Root, @"request\" + id + ".req"), id);   // the hand-off: the client does the work
                return 0;
            }
            Client(id);   // the cold start: this process becomes Steam and stays
            return 0;
        }
        return 1;
    }
}
