using System;
using System.Collections.Generic;

namespace Dashboard;

/// <summary>One row of the table. The names come from shared lists, so a row holds no text of its own.</summary>
public sealed class Order(int index, uint hash)
{
    public int Index { get; } = index;
    public int Cents { get; } = 500 + (int)((hash >> 16) % 50_000);
    public string Customer { get; } = Orders.Customers[hash % 256];
    public string City { get; } = Orders.Cities[(hash >> 8) % 12];
    public string Status { get; } = Orders.Statuses[(hash >> 12) % 4];

    public string Id => "#" + (100_000 + Index);
    public string Amount => $"${Cents / 100}.{Cents % 100:00}";
}

/// <summary>The rows and the chart of SPEC.md, and what the search field and the sort button do with them.</summary>
public static class Orders
{
    static readonly string[] First =
        ["Ada", "Ben", "Cleo", "Dan", "Eva", "Finn", "Gita", "Hugo", "Ines", "Jon", "Kira", "Leo", "Mona", "Nils", "Olga", "Paul"];
    static readonly string[] Last =
        ["Adler", "Berg", "Costa", "Dahl", "Evans", "Fuchs", "Grant", "Holm", "Ito", "Jansen", "Klein", "Lopez", "Meyer", "Novak", "Okoye", "Price"];

    internal static readonly string[] Cities =
        ["Berlin", "Porto", "Oslo", "Lima", "Kyoto", "Cairo", "Quito", "Turin", "Ghent", "Perth", "Accra", "Malmo"];
    internal static readonly string[] Statuses = ["Paid", "Open", "Sent", "Refunded"];
    internal static readonly string[] Customers = NameCustomers();

    public static uint Hash(int index) => unchecked((uint)(((ulong)index + 1) * 2_654_435_761));

    public static Order[] Create(int count)
    {
        var orders = new Order[count];
        for (int i = 0; i < count; i++) orders[i] = new Order(i, Hash(i));
        return orders;
    }

    public static int BarPercent(int bar) => 20 + (int)(Hash(bar) % 80);

    /// <summary>The rows whose customer or city holds <paramref name="query"/>, by id or by amount (lowest first).</summary>
    public static Order[] Select(Order[] orders, string query, bool byAmount)
    {
        var found = query.Length == 0 ? orders : Array.FindAll(orders, order =>
            order.Customer.Contains(query, StringComparison.OrdinalIgnoreCase)
            || order.City.Contains(query, StringComparison.OrdinalIgnoreCase));
        if (!byAmount) return found;

        var sorted = (Order[])found.Clone();
        Array.Sort(sorted, static (a, b) => a.Cents != b.Cents ? a.Cents.CompareTo(b.Cents) : a.Index.CompareTo(b.Index));
        return sorted;
    }

    static string[] NameCustomers()
    {
        var names = new string[256];
        for (int i = 0; i < names.Length; i++) names[i] = First[i % 16] + " " + Last[i / 16];
        return names;
    }
}
