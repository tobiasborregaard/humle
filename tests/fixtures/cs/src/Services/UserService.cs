using System;
using Acme.Models;

namespace Acme.Services
{
    public delegate void Saved(User user);

    /// <summary>Keeps users in memory.</summary>
    [Serializable]
    public partial class UserService : IRepo<User>
    {
        private readonly Dictionary<string, User> _users = new();
        public event Saved? OnSaved;

        public int Count => _users.Count;
        public string Label { get; set; } = "users";

        public UserService(string label)
        {
            Label = label;
        }

        /// <summary>Looks a user up by name.</summary>
        public User? Find(string name)
        {
            return _users.TryGetValue(name, out var u) ? u : null;
        }

        public void Save(User item)
        {
            _users[item.Name] = item;
            OnSaved?.Invoke(item);
        }

        private static int Score(User u, int bonus) => u.Age + bonus;

        public class Stats
        {
            public int Total { get; init; }
        }
    }

    public partial class UserService
    {
        internal void Clear() => _users.Clear();
    }
}
