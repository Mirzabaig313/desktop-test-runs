using System;
using AwAUI.UI;

namespace Dashboard;

/// <summary>Runs one scenario of SPEC.md on the window's own clock and writes the marks to standard output.</summary>
public sealed class Scenario(string name, DashboardState state, UIClock clock, Action exit)
{
    const double RowStep = 24;

    public void Start()
    {
        Mark("first-frame");
        After(TimeSpan.FromSeconds(1), Begin);
    }

    void Begin()
    {
        Mark("begin");
        switch (name)
        {
            case "rest": After(TimeSpan.FromSeconds(10), End); break;
            case "scroll": Repeat(625, 16, step => state.Scroll.JumpTo(0, state.Scroll.OffsetY + (step < 313 ? RowStep : -RowStep))); break;
            case "sort": Repeat(20, 250, _ => state.ToggleSort()); break;
            case "search": Repeat(20, 250, step => state.Search(step % 2 == 0 ? "ada" : "")); break;
            case "live": Repeat(100, 100, state.Tick); break;
        }
    }

    public static bool Exists(string name) => name is "rest" or "scroll" or "sort" or "search" or "live";

    /// <summary>Calls <paramref name="act"/> at fixed times from now, so that a slow step does not move the later ones.</summary>
    void Repeat(int count, int milliseconds, Action<int> act)
    {
        var start = clock.Now;
        void Next(int step)
        {
            if (step == count) { End(); return; }
            var due = start + TimeSpan.FromMilliseconds((double)milliseconds * (step + 1));
            After(due - clock.Now, () => { act(step); Next(step + 1); });
        }
        Next(0);
    }

    void End()
    {
        Mark("end");
        After(TimeSpan.FromSeconds(1), exit);
    }

    void After(TimeSpan delay, Action act) => clock.Schedule(delay > TimeSpan.Zero ? delay : TimeSpan.Zero, act);

    static void Mark(string mark)
    {
        Console.Out.WriteLine(mark);
        Console.Out.Flush();
    }
}
