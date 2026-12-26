# Looks for the titles of the tests `by_hand` and `by_hand_control` (src/tray/tests.rs) in what Windows
# keeps of icons and notifications for this user. It prints where one was found, never a value, and
# changes nothing.
#
#   powershell -ExecutionPolicy Bypass -File tests\kept-titles.ps1
#
# Explorer writes its list of icons when it ends, so sign out and in between a test and this script.
# Exit code 0: only the control's title was found. 1: a live update's title was found. 2: the control's
# title was not found, so the script proves nothing here.

$ErrorActionPreference = 'Stop'
$live = 'fbtitle'
$control = 'fbcontrol'
# One character for each byte, so that bytes can be searched as text.
$bytesAsText = [Text.Encoding]::GetEncoding(28591)

# Explorer's list has its texts turned by 13 letters.
function Rot13([string]$text) {
    -join ($text.ToCharArray() | ForEach-Object {
        $code = [int]$_
        if ($code -ge 97 -and $code -le 122) { [char](97 + ($code - 97 + 13) % 26) } else { $_ }
    })
}

function Test-Bytes([byte[]]$bytes, [string]$text) {
    $all = $bytesAsText.GetString($bytes)
    foreach ($form in @($text, (Rot13 $text))) {
        foreach ($encoding in @([Text.Encoding]::Unicode, [Text.Encoding]::UTF8)) {
            $wanted = $bytesAsText.GetString($encoding.GetBytes($form))
            if ($all.IndexOf($wanted, [StringComparison]::Ordinal) -ge 0) { return $true }
        }
    }
    return $false
}

# The bytes of every value of a registry key, and of the keys below it.
function Get-KeyBytes([string]$path) {
    if (-not (Test-Path $path)) { return }
    foreach ($key in @(Get-Item $path) + @(Get-ChildItem $path -Recurse)) {
        foreach ($name in $key.GetValueNames()) {
            $value = $key.GetValue($name)
            if ($value -is [byte[]]) { , $value }
            elseif ($value -is [string]) { , [Text.Encoding]::Unicode.GetBytes($value) }
        }
    }
}

# Windows has the database open, so the file is shared with it.
function Get-FileBytes([string]$path) {
    if (-not (Test-Path $path)) { return }
    $share = [IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete
    $file = New-Object IO.FileStream($path, [IO.FileMode]::Open, [IO.FileAccess]::Read, $share)
    try {
        $copy = New-Object IO.MemoryStream
        $file.CopyTo($copy)
        , $copy.ToArray()
    } finally { $file.Dispose() }
}

$local = 'HKCU:\Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\TrayNotify'
$database = "$env:LOCALAPPDATA\Microsoft\Windows\Notifications\wpndatabase.db"
$places = [ordered]@{
    'TrayNotify (Explorer''s icons)'         = @(Get-KeyBytes $local)
    'NotifyIconSettings (Windows 11''s icons)' = @(Get-KeyBytes 'HKCU:\Control Panel\NotifyIconSettings')
    'wpndatabase.db (notifications)'        = @(Get-FileBytes $database)
    'wpndatabase.db-wal (notifications)'    = @(Get-FileBytes "$database-wal")
}

$found = @{ $live = $false; $control = $false }
foreach ($place in $places.Keys) {
    foreach ($title in @($control, $live)) {
        $hits = @($places[$place] | Where-Object { Test-Bytes $_ $title }).Count
        if ($hits -gt 0) { $found[$title] = $true }
        "{0}: {1} {2}, in {3} values" -f $place, $title,
            $(if ($hits -gt 0) { 'FOUND' } else { 'not found' }), $places[$place].Count
    }
}
if ($found[$live]) { 'A live update''s title was kept.'; exit 1 }
if (-not $found[$control]) { 'The control''s title was not found: this run proves nothing.'; exit 2 }
'Only the control''s title was kept.'
exit 0
