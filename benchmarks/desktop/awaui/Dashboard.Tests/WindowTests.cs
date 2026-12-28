using System;
using System.IO;
using AwAUI;
using AwAUI.Headless;
using AwAUI.Imaging;
using AwAUI.Platform;
using AwAUI.Render;
using AwAUI.Text;
using AwAUI.Themes.Fluent;
using AwAUI.UI;
using Xunit;

namespace Dashboard.Tests;

/// <summary>
/// Draws the window without a screen, the way AwAUI's own SamplePreview tool does. With DASHBOARD_PICTURES set to a
/// folder, the pictures are kept there.
/// </summary>
public sealed class WindowTests
{
    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public void Shows_the_state_the_controls_write(bool everyRow)
    {
        var state = new DashboardState(1_000, everyRow);
        var platform = new HeadlessPlatform { DefaultScale = 2 };
        var window = (HeadlessWindow)platform.CreateWindow(new WindowOptions { Size = new Size(1200, 800) });
        using var renderer = new SoftwareRenderBackend();
        var clock = new ManualUIClock();
        UIRoot root = null!;
        var fonts = new FontCollection { SystemFonts = SystemFonts.Default };
        var lifetime = new SingleViewApplicationLifetime(window, platform, renderer, new DefaultTextEngine(fonts))
        {
            HostConfiguring = host =>
            {
                root = host.Root;
                host.Root.Clock = clock;
                host.UseFluentTheme();
                FluentTheme.SetVariant(host.Root, FluentThemeVariant.Light);
            },
        };
        using var session = lifetime.Attach(new App(state), []);
        string name = everyRow ? "all" : "virtual";

        Draw("start");
        Assert.Contains("#100000", root.RootElement.TextContent);
        Assert.Equal(everyRow, root.RootElement.TextContent.Contains("#100999"));

        state.Scroll.JumpTo(0, 32 * 500);
        Draw("scrolled");
        Assert.Contains("#100505", root.RootElement.TextContent);

        state.Scroll.JumpTo(0, 0);
        state.ToggleSort();
        Draw("sorted");
        Assert.Contains("#100984", root.RootElement.TextContent);

        state.Search("ada");
        state.Tick(0);
        Draw("search");
        Assert.DoesNotContain("Ben", root.RootElement.TextContent);
        Assert.Contains("1,001", root.RootElement.TextContent);

        void Draw(string step)
        {
            for (int i = 0; i < 12; i++) { clock.Advance(platform.FrameInterval); platform.RunFrame(); }
            if (Environment.GetEnvironmentVariable("DASHBOARD_PICTURES") is { Length: > 0 } folder)
                PngCodec.Save(window.Framebuffer!, Path.Combine(folder, $"{name}-{step}.png"));
        }
    }
}
