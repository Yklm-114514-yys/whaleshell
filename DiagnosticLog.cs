using System.Text;

namespace WhaleShell;

internal static class DiagnosticLog
{
    private const long MaxSize = 512 * 1024;

    public static string DirectoryPath => Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "WhaleShell", "logs");
    public static string FilePath => Path.Combine(DirectoryPath, "app.log");

    public static void Write(string message)
    {
        try
        {
            Directory.CreateDirectory(DirectoryPath);
            var file = new FileInfo(FilePath);
            if (file.Exists && file.Length > MaxSize)
            {
                string oldPath = Path.Combine(DirectoryPath, "app.old.log");
                File.Move(FilePath, oldPath, true);
            }
            string line = $"[{DateTime.Now:yyyy-MM-dd HH:mm:ss.fff}] {message}\r\n";
            File.AppendAllText(FilePath, line, new UTF8Encoding(false));
        }
        catch (Exception)
        {
        }
    }
}
