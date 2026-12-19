# Generates test fixtures under C:\Users\chenf\AppData\Local\Temp\opencode\ (never in the repo).
param(
    [string]$Root = "C:\Users\chenf\AppData\Local\Temp\opencode\drag-drop-fixtures"
)

$ErrorActionPreference = "Stop"

# Safety guard: only ever delete/recreate a dedicated drag-drop folder under the temp opencode dir.
$full = [System.IO.Path]::GetFullPath($Root)
if ($full -notlike "*\Temp\opencode\drag-drop-*") {
    throw "Refusing to write fixtures outside the opencode temp dir: $full"
}
if (Test-Path $full) {
    Remove-Item -Recurse -Force $full
}

$album = Join-Path $full "album"
$sub = Join-Path $album "sub"
$deep = Join-Path $sub "deep"
$empty = Join-Path $album "empty-sub"
New-Item -ItemType Directory -Force -Path $full, $album, $sub, $deep, $empty | Out-Null

# A real 1x1 PNG so "open with default program" / dialog selection have a valid image.
$pngBase64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="
$pngBytes = [Convert]::FromBase64String($pngBase64)

[IO.File]::WriteAllBytes((Join-Path $full "still.png"), $pngBytes)
[IO.File]::WriteAllBytes((Join-Path $full "panorama.jpg"), $pngBytes)
[IO.File]::WriteAllBytes((Join-Path $full "movie.mp4"), [Text.Encoding]::ASCII.GetBytes("not-a-real-mp4"))
[IO.File]::WriteAllText((Join-Path $full "notes.txt"), "unsupported text file (filtered by BrowseDropRules)")

[IO.File]::WriteAllBytes((Join-Path $album "cover.jpg"), $pngBytes)
[IO.File]::WriteAllBytes((Join-Path $album "UPPER.JPG"), $pngBytes)
[IO.File]::WriteAllText((Join-Path $album "readme.txt"), "non-media inside a folder (skipped by FolderScanner rules)")
[IO.File]::WriteAllBytes((Join-Path $sub "clip.mp4"), [Text.Encoding]::ASCII.GetBytes("not-a-real-mp4"))
[IO.File]::WriteAllBytes((Join-Path $deep "extra.webp"), $pngBytes)

Write-Output "Fixtures generated at: $full"
Get-ChildItem -Recurse $full | ForEach-Object {
    $rel = $_.FullName.Substring($full.Length + 1)
    $kind = if ($_.PSIsContainer) { "DIR " } else { "FILE" }
    Write-Output ("  {0} {1}" -f $kind, $rel)
}
