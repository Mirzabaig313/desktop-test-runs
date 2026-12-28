using AwAUI;
using AwAUI.Platform;
using AwAUI.UI;

namespace Dashboard;

public sealed class App(DashboardState state) : Application
{
    protected override Node CreateMainView() => new MainPage { Model = state };

    protected override void ConfigureMainWindow(WindowOptions options)
    {
        options.Title = "Dashboard";
        options.Size = new Size(1200, 800);
    }
}
