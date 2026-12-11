// Lab uninstaller of no known kind (never shipped): asks Yes or No in a message box and, on Yes, removes its own Uninstall entry and exits 0.
// The quiet-uninstall batch scenario proves that the product runs such a program with its window (the guest clicker answers Yes) and never with
// a made-up quiet command. Keep this file ASCII-only.
using System;
using System.Windows.Forms;
using Microsoft.Win32;

public static class LabAsk
{
    [STAThread]
    public static int Main(string[] args)
    {
        if (MessageBox.Show("Remove Lab Ask?", "Lab Ask uninstall", MessageBoxButtons.YesNo) != DialogResult.Yes) return 1;
        using (RegistryKey hive = RegistryKey.OpenBaseKey(RegistryHive.CurrentUser, RegistryView.Registry64))
        using (RegistryKey key = hive.OpenSubKey(@"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall", true))
        {
            if (key != null) key.DeleteSubKeyTree("LabAsk", false);
        }
        return 0;
    }
}
