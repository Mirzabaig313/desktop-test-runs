# Whether Windows finds the folder of the user's local app data through the program's variables, and
# whether it still does when it is given the user's token. It changes the variables of this process
# only, and makes and removes one folder below the temporary one.
$ErrorActionPreference = 'Stop'
$lines = [System.Collections.Generic.List[string]]::new()
$isBad = $false
Add-Type -Namespace Probe -Name Folder -MemberDefinition @'
[DllImport("shell32.dll", ExactSpelling = true)]
public static extern int SHGetKnownFolderPath(ref Guid id, uint flags, IntPtr token, out IntPtr path);

public static string Ask(IntPtr token)
{
    Guid id = new Guid("F1B32785-6FBA-4FCF-9D55-7B8E7F157091");
    IntPtr path;
    int code = SHGetKnownFolderPath(ref id, 0, token, out path);
    string text = code == 0 ? Marshal.PtrToStringUni(path) : "0x" + code.ToString("X8");
    Marshal.FreeCoTaskMem(path);
    return text;
}
'@
try {
    $real = [Probe.Folder]::Ask([IntPtr]::Zero)
    $elsewhere = Join-Path $env:TEMP "store-folder-$PID"
    New-Item -ItemType Directory "$elsewhere\AppData\Local" | Out-Null
    $rights = [System.Security.Principal.TokenAccessLevels] 'Query, Impersonate, Duplicate'
    $me = [System.Security.Principal.WindowsIdentity]::GetCurrent($rights)
    $before = $env:USERPROFILE, $env:LOCALAPPDATA
    foreach ($set in 'neither', 'USERPROFILE', 'LOCALAPPDATA', 'both') {
        $env:USERPROFILE, $env:LOCALAPPDATA = $before
        if ($set -in 'USERPROFILE', 'both') { $env:USERPROFILE = $elsewhere }
        if ($set -in 'LOCALAPPDATA', 'both') { $env:LOCALAPPDATA = "$elsewhere\AppData\Local" }
        foreach ($how in 'no token', 'the token') {
            $token = if ($how -eq 'the token') { $me.Token } else { [IntPtr]::Zero }
            $answer = [Probe.Folder]::Ask($token)
            $where = if ($answer -eq $real) { "the user's own folder" }
                elseif ($answer -like "*store-folder-$PID\AppData\Local") { 'THE OTHER FOLDER' }
                elseif ($answer -like '0x*') { $answer }
                else { 'a third folder' }
            $lines.Add("set elsewhere: $set, with ${how}: $where")
        }
    }
} catch {
    $lines.Add("NOT ANSWERED: line $($_.InvocationInfo.ScriptLineNumber), $($_.Exception.GetType().Name)")
    $isBad = $true
} finally {
    if ($before) { $env:USERPROFILE, $env:LOCALAPPDATA = $before }
    if ($elsewhere -and (Test-Path $elsewhere)) { Remove-Item $elsewhere -Recurse -Force }
}
Write-Output $lines
$level = if ($isBad) { 'error' } else { 'notice' }
Write-Output "::$level title=The folder and the variables::$(($lines -join "`n").Replace('%', '%25').Replace("`n", '%0A'))"
if ($isBad) { exit 1 }
exit 0
