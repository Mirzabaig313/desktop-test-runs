# Dashboard in AwAUI

AwAUI 0.3.29 (NuGet, exact versions and lock files), .NET 11 (SDK 11.0.101: the markup compiler of 0.3.29 does not load in the .NET 10 SDK 10.0.405), Fluent theme.

```sh
dotnet test Dashboard.Tests        # DASHBOARD_PICTURES=<folder> also keeps headless pictures of the window
dotnet publish Dashboard -c Release -r osx-arm64 -p:SizeOptimized=true -o out
out/Dashboard --rows 1000 --run rest --table virtual      # marks on standard output
```

NativeAOT is on in `Dashboard/Directory.Build.props`; `SizeOptimized` is the setting AwAUI's performance guide adds to it. The app is the one file `out/Dashboard`; `Dashboard.dSYM` is not part of it.

By hand: the chart (24 boxes) and the table's rows and header. The rows are in `ItemsRepeater`, AwAUI's list for many rows, because its `DataGrid` cannot be scrolled from code.
