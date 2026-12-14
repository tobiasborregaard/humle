namespace Acme.Models;

/// <summary>
/// A registered user.
/// </summary>
public record User(string Name, int Age = 0);

public enum Role
{
    Guest,
    Admin,
}

public interface IRepo<T>
{
    T? Find(string name);
    void Save(T item);
}
