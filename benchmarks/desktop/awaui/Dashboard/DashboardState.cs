using System.Linq;
using AwAUI.UI;

namespace Dashboard;

/// <summary>A card: its label, its number and how the number is written.</summary>
public sealed class Metric(string label, decimal value, string format)
{
    public string Label { get; } = label;
    public string Format { get; } = format;
    public State<decimal> Value { get; } = new(value);
}

/// <summary>What the window shows. The controls and the scenarios write the same state.</summary>
public sealed class DashboardState
{
    readonly Order[] _orders;

    public DashboardState(int rows, bool everyRow)
    {
        _orders = Orders.Create(rows);
        EveryRow = everyRow;
        Visible = new(() => Orders.Select(_orders, Query.Value, ByAmount.Value));
        Metrics =
        [
            new("Orders", rows, "#,0"),
            new("Revenue", _orders.Sum(static order => (long)order.Cents) / 100m, "$#,0.00"),
            new("Customers", _orders.Select(static order => order.Customer).Distinct().Count(), "#,0"),
            new("Refunds", _orders.Count(static order => order.Status == "Refunded"), "#,0"),
        ];
        Bars = [.. Enumerable.Range(0, 24).Select(static bar => new State<int>(Orders.BarPercent(bar)))];
    }

    /// <summary>`--table all`: every row is an element, without the virtualised list.</summary>
    public bool EveryRow { get; }

    public State<string> Query { get; } = new("");
    public State<bool> ByAmount { get; } = new(false);
    public Computed<Order[]> Visible { get; }
    public ScrollController Scroll { get; } = new();
    public Metric[] Metrics { get; }
    public State<int>[] Bars { get; }

    public void Search(string text) => Query.Value = text;

    public void ToggleSort() => ByAmount.Value = !ByAmount.Peek();

    /// <summary>One step of `live`: the four numbers and one bar change together.</summary>
    public void Tick(int step) => Reactive.Batch(() =>
    {
        Metrics[0].Value.Value += 1;
        Metrics[1].Value.Value += new Order(step, Orders.Hash(step)).Cents / 100m;
        Metrics[2].Value.Value += 1;
        Metrics[3].Value.Value += 1;
        Bars[step % Bars.Length].Value = Orders.BarPercent(Bars.Length + step);
    });
}
