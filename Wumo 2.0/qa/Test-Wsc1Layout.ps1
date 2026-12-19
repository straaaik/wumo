#requires -Version 7.4
# Проверяем только формат записи между BinaryWriter, Rust и BinaryReader.
# Нет файлов истории, DPAPI, реальных имён форматов из системы и буфера обмена.
. "$PSScriptRoot/Rust.ps1"
$env:CARGO_NET_OFFLINE = 'true'
cargo build --locked -p wumo-clipboard --example wsc1_layout
$start = [Diagnostics.ProcessStartInfo]::new("$base/target/debug/examples/wsc1_layout.exe")
$start.UseShellExecute = $false
$start.CreateNoWindow = $true
$start.RedirectStandardInput = $true
$start.RedirectStandardOutput = $true
$child = [Diagnostics.Process]::Start($start)
try {
    $time = [DateTime]::FromBinary([long]0x48de000000000123)
    $writer = [IO.BinaryWriter]::new($child.StandardInput.BaseStream)
    $writer.Write([int]4)
    $writer.Write($time.ToBinary())
    $writer.Write([int]7)
    $writer.Write('key')
    $writer.Write('Ж' * 64)
    $writer.Write('Пример 🧩')
    $writer.Write($true)
    $writer.Write([int]2)
    $writer.Write('C:\Макет\деталь.stl')
    $writer.Write('C:\Макет\сборка.stl')
    $writer.Write([int]2)
    $writer.Write([int]0)
    $writer.Write($false)
    $writer.Write([uint32]17)
    $writer.Write([int]-1)
    $writer.Write($false)
    $writer.Write([int]4)
    $writer.Write([byte[]](0,1,2,255))
    $writer.Write($true)
    $writer.Write('FileContents')
    $writer.Write([int]2)
    $writer.Write($true)
    $writer.Write([int]3)
    $writer.Write([byte[]](255,0,254))
    $writer.Dispose()
    # Ответ заведомо меньше размера канала. Код клиента жёстко ограничивает вход.
    if (!$child.WaitForExit(5000) -or $child.ExitCode -ne 0) { throw 'Ошибка при чтении в Rust' }
    $reader = [IO.BinaryReader]::new($child.StandardOutput.BaseStream)
    if ($reader.ReadInt32() -ne 4 -or $reader.ReadInt64() -ne $time.ToBinary() -or
        $reader.ReadInt32() -ne 8 -or $reader.ReadString() -cne 'key' -or
        $reader.ReadString() -cne ('Ж' * 64) -or $reader.ReadString() -cne 'Копия 🧩' -or
        !$reader.ReadBoolean()) { throw 'Ошибка заголовка записи' }
    if ($reader.ReadInt32() -ne 2 -or $reader.ReadString() -cne 'C:\Макет\сборка.stl' -or
        $reader.ReadString() -cne 'C:\Макет\деталь.stl') { throw 'Ошибка списка путей' }
    if ($reader.ReadInt32() -ne 2 -or $reader.ReadInt32() -ne 0 -or $reader.ReadBoolean() -or
        $reader.ReadUInt32() -ne 17 -or $reader.ReadInt32() -ne -1 -or $reader.ReadBoolean() -or
        $reader.ReadInt32() -ne 4 -or [Convert]::ToHexString($reader.ReadBytes(4)) -cne '000102FF') {
        throw 'Ошибка числового формата или индекса картинки'
    }
    if (!$reader.ReadBoolean() -or $reader.ReadString() -cne 'FileContents' -or
        $reader.ReadInt32() -ne 3 -or !$reader.ReadBoolean() -or $reader.ReadInt32() -ne 3 -or
        [Convert]::ToHexString($reader.ReadBytes(3)) -cne 'FF00FE' -or $reader.BaseStream.ReadByte() -ne -1) {
        throw 'Ошибка именованного формата или индекса потока'
    }
    $reader.Dispose()
    'PASS BinaryWriter -> Rust -> BinaryReader time=true utf8=true paths=2 payloads=2 indexed=true eof=true'
} finally {
    if (!$child.HasExited) { $child.Kill() }
    $child.Dispose()
}
