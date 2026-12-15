using Acme.Models;
using Acme.Services;

namespace Acme;

public static class Program
{
    public static void Main(string[] args)
    {
        var svc = new UserService("main");
        svc.Save(new User("ada", 36));
        Console.WriteLine(svc.Find("ada"));
    }
}
