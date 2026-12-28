using System.Linq;
using Xunit;

namespace Dashboard.Tests;

/// <summary>The values of SPEC-VECTORS.md.</summary>
public sealed class OrdersTests
{
    static readonly Order[] Million = Orders.Create(1_000_000);

    [Theory]
    [InlineData(0, "#100000", "Ben Lopez", "Porto", "Refunded", "$410.03")]
    [InlineData(1, "#100001", "Cleo Grant", "Malmo", "Refunded", "$159.70")]
    [InlineData(2, "#100002", "Dan Berg", "Porto", "Sent", "$64.74")]
    [InlineData(999, "#100999", "Ines Grant", "Malmo", "Open", "$27.27")]
    [InlineData(99_999, "#199999", "Ada Klein", "Berlin", "Refunded", "$266.27")]
    [InlineData(999_999, "#1099999", "Ada Evans", "Quito", "Paid", "$151.69")]
    public void Row(int index, string id, string customer, string city, string status, string amount)
    {
        var order = Million[index];
        Assert.Equal((id, customer, city, status, amount), (order.Id, order.Customer, order.City, order.Status, order.Amount));
    }

    [Fact]
    public void Bars() => Assert.Equal(
        [21, 86, 87, 72, 57, 58, 43, 44, 29, 94, 95, 80, 65, 66, 51, 52, 37, 22, 23, 88, 89, 74, 59, 60],
        Enumerable.Range(0, 24).Select(Orders.BarPercent));

    [Theory]
    [InlineData(1_000, 62)]
    [InlineData(100_000, 6_250)]
    public void Search(int rows, int found)
    {
        var orders = Orders.Create(rows);
        var result = Orders.Select(orders, "ada", byAmount: false);
        Assert.Equal(found, result.Length);
        Assert.Equal([15, 31, 47], result.Take(3).Select(order => order.Index));
        Assert.Equal(found, Orders.Select(orders, "ADA", byAmount: false).Length);
        Assert.Empty(Orders.Select(orders, "nobody", byAmount: false));
        Assert.Same(orders, Orders.Select(orders, "", byAmount: false));
    }

    [Theory]
    [InlineData(1_000, new[] { 984, 609, 607 }, 50_487)]
    [InlineData(100_000, new[] { 8736, 59285, 10945 }, 50_498)]
    public void Sort(int rows, int[] lowest, int highest)
    {
        var orders = Orders.Create(rows);
        var result = Orders.Select(orders, "", byAmount: true);
        Assert.Equal(lowest, result.Take(3).Select(order => order.Index));
        Assert.Equal(highest, result[^1].Cents);
        Assert.Equal(0, orders[0].Index);
    }
}
