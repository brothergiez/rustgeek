var builder = WebApplication.CreateSlimBuilder(args);
builder.Logging.ClearProviders();
builder.WebHost.UseUrls("http://127.0.0.1:18084");
var app = builder.Build();

app.MapGet("/plaintext", () => "Hello, World!");
app.MapGet("/json", () => new Message("Hello, World!"));
app.MapGet("/users/{id}", (ulong id) => id.ToString());
app.MapPost("/items", (List<Item> items) => items);

app.Run();

record Message(string message);
record Item(ulong Id, string Name, bool Active);
