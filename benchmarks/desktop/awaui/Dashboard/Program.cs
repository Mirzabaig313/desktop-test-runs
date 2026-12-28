using System;
using AwAUI.Desktop;
using AwAUI.Themes.Fluent;
using AwAUI.UI;

namespace Dashboard;

public static class Program
{
    public static int Main(string[] args)
    {
        string run = Option(args, "--run", "rest");
        string table = Option(args, "--table", "virtual");
        if (!int.TryParse(Option(args, "--rows", "1000"), out int rows) || rows < 1
            || !Scenario.Exists(run) || table is not ("all" or "virtual"))
        {
            Console.Error.WriteLine("dashboard --rows <n> --run rest|scroll|sort|search|live [--table all|virtual]");
            return 2;
        }

        var state = new DashboardState(rows, everyRow: table == "all");
        return AwAppBuilder.Create()
            .ConfigureHost(host =>
            {
                FluentTheme.SetVariant(host.Root, FluentThemeVariant.Light);
                host.FrameCompleted += OnFrame;

                // Raised after the frame went to the renderer; the first drawn one starts the scenario.
                void OnFrame(UIHost drawn)
                {
                    if (!drawn.LastFrame.Rendered) return;
                    drawn.FrameCompleted -= OnFrame;
                    new Scenario(run, state, drawn.Root.Clock!, () => Application.Current!.Lifetime!.Shutdown(0)).Start();
                }
            })
            .RunApplication(new App(state), args);
    }

    static string Option(string[] args, string name, string fallback)
    {
        int at = Array.IndexOf(args, name);
        return at >= 0 && at + 1 < args.Length ? args[at + 1] : fallback;
    }
}
