using System.Drawing.Imaging;
using PixelThumbs;

// Только изготовленные стендом сетки. Вызываем эталонный декодер из копии M0.
// В Wumo.exe эта сборка и среда .NET не входят.
if (args is not [var fixtures, var output]) throw new ArgumentException();
if (fixtures == "--3mf")
{
    var style = new ThumbnailStyle { UseSourceColors = true };
    var path = Path.Combine(output, "assembly.3MF");
    Compare(path, "assembly.3mf", style with { Yaw = 0, Pitch = 0, Lighting = 0 });
    Compare(path, "assembly.3mf.iso", style);
    return 0;
}
foreach (var suffix in new[] { "obj", "ply" })
{
    Compare(Path.Combine(fixtures, "triangle." + suffix), "export." + suffix, new ThumbnailStyle());
    string bracket = Path.Combine(output, "probe", "bracket." + suffix);
    var rgb = new ThumbnailStyle { UseSourceColors = true };
    Compare(bracket, "bracket." + suffix, rgb with { Yaw = 0, Pitch = 0, Lighting = 0 });
    Compare(bracket, "bracket." + suffix + ".iso", rgb);
}
if (File.Exists(Path.Combine(output,"assembly.glb")))
{
    foreach (var suffix in new[] { "glb", "gltf" })
    {
        Compare(Path.Combine(fixtures, "triangle." + suffix), "export." + suffix, new ThumbnailStyle());
        var path = Path.Combine(output, "assembly." + suffix);
        var rgb = new ThumbnailStyle { UseSourceColors = true };
        Compare(path, "assembly." + suffix, rgb with { Yaw = 0, Pitch = 0, Lighting = 0 });
        Compare(path, "assembly." + suffix + ".iso", rgb);
    }
}
return 0;

void Compare(string path, string name, ThumbnailStyle style)
{
    using var stream = File.OpenRead(path);
    using var reference = MeshRenderer.Render(stream, Path.GetExtension(path), 512, style)
        ?? throw new InvalidDataException($"Нет эталона {name}");
    using var actual = new Bitmap(Path.Combine(output, name + ".png"));
    reference.Save(Path.Combine(output, "legacy." + name + ".png"), ImageFormat.Png);
    if (actual.Size != reference.Size || actual.Width != 512 || actual.Height != 512)
        throw new InvalidDataException($"Размер кадра {name}");
    int alpha = 0, color = 0, filled = 0;
    for (int y = 0; y < 512; ++y)
    for (int x = 0; x < 512; ++x)
    {
        Color expected = reference.GetPixel(x, y), result = actual.GetPixel(x, y);
        if (result.A != 0) ++filled;
        if (expected.A != result.A) ++alpha;
        else if (expected.ToArgb() != result.ToArgb()) ++color;
    }
    Console.WriteLine($"{name} pixels=262144 occupied={filled} alpha_diff={alpha} rgb_diff={color}");
    if (filled == 0 || alpha + color != 0)
        throw new InvalidDataException($"Расхождение с 1.1.0 в кадре {name}");
}
