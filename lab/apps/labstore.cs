// The lab's Store-app stand-in (never shipped): a window program that stays open for an hour so the package counts as running. Keep this file ASCII-only.
using System;
using System.Windows.Forms;

public static class LabStore
{
    [STAThread]
    public static void Main()
    {
        Form w = new Form();
        w.Text = "Lab Store App";
        w.ShowInTaskbar = true;
        w.WindowState = FormWindowState.Minimized;
        Timer t = new Timer();
        t.Interval = 3600000;
        t.Tick += delegate { w.Close(); };
        t.Start();
        Application.Run(w);
    }
}
