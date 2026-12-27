# What Windows' encryption says to a second user of the machine, after that user changed the
# password, after an administrator reset it, and when the user's master key is away. It makes one
# local user with a random password and takes it away at the end, with its profile and its files.
#
# The steps are the test `a_script_is_told_the_codes` of the crate's own tests: the test program runs
# as the user it asks about, and notes codes and answers, never a name, a path or a value.
#
# Usage: ../tools/store-users.ps1            from framebind/
#        tools/store-users.ps1 -Clean        takes away what a run that was ended left
param([switch] $Clean)

$ErrorActionPreference = 'Stop'
$user = 'fbstoreprobe'
$folder = 'C:\fbstoreprobe'
$test = 'win32::tests::steps::a_script_is_told_the_codes'
$exe = "$folder\store-tests.exe"
$lines = [System.Collections.Generic.List[string]]::new()
$script:isBad = $false

function New-Password { 'Aa1!' + [guid]::NewGuid().ToString('N') }

function As-Secure([string] $text) { ConvertTo-SecureString $text -AsPlainText -Force }

function Note([string] $line) {
    $lines.Add($line)
    Write-Output $line
}

# The user's number, or nothing when there is no such user.
function Find-User {
    try {
        [System.Security.Principal.NTAccount]::new($env:COMPUTERNAME, $user).Translate(
            [System.Security.Principal.SecurityIdentifier]).Value
    } catch [System.Security.Principal.IdentityNotMappedException] { }
}

function Remove-Probe {
    $sid = Find-User
    if ($sid) {
        # The profile stays loaded for a moment after the user's last program ended.
        foreach ($try in 1..10) {
            $profileOfUser = Get-CimInstance Win32_UserProfile -Filter "SID='$sid'"
            if (-not $profileOfUser) { break }
            try { $profileOfUser | Remove-CimInstance } catch { Start-Sleep -Seconds 2 }
        }
        $machine = [System.DirectoryServices.DirectoryEntry]::new("WinNT://$env:COMPUTERNAME,computer")
        $machine.Children.Remove($machine.Children.Find($user, 'user'))
        if (Get-CimInstance Win32_UserProfile -Filter "SID='$sid'") { throw 'the profile is still there' }
    }
    if (Test-Path $folder) { Remove-Item $folder -Recurse -Force }
    if (Find-User) { throw 'the user is still there' }
}

if ($Clean) {
    Remove-Probe
    Write-Output 'clean'
    exit 0
}

# The notes of the steps, and how the test ended. The program ran and wrote its output to a file.
function Get-Answers([string] $out, [string] $notes) {
    if (Test-Path $notes) { Get-Content $notes }
    Get-Content $out | Where-Object { $_ -cmatch 'panicked|^test result' }
}

# The steps, run as this user.
function Invoke-Here([string] $steps) {
    $id = [guid]::NewGuid().ToString('N')
    $env:FRAMEBIND_STORE_STEPS = $steps
    $env:FRAMEBIND_STORE_NOTES = "$folder\$id.notes"
    & $exe --ignored --exact --nocapture $test *> "$folder\$id.txt"
    $env:FRAMEBIND_STORE_STEPS = $null
    $env:FRAMEBIND_STORE_NOTES = $null
    Get-Answers "$folder\$id.txt" "$folder\$id.notes"
}

# The same as the second user, with the profile loaded, as a sign-in does.
function Invoke-AsUser([string] $password, [string] $steps) {
    $id = [guid]::NewGuid().ToString('N')
    $script = "$folder\$id.cmd"
    $out = "$folder\$id.txt"
    Set-Content -Path $script -Encoding ascii -Value @(
        '@echo off'
        "set FRAMEBIND_STORE_STEPS=$steps"
        "set FRAMEBIND_STORE_NOTES=$folder\$id.notes"
        "`"$exe`" --ignored --exact --nocapture $test > `"$out`" 2>&1"
    )
    $credential = [pscredential]::new("$env:COMPUTERNAME\$user", (As-Secure $password))
    $start = @{
        FilePath         = "$env:SystemRoot\System32\cmd.exe"
        ArgumentList     = "/d /c `"$script`""
        Credential       = $credential
        LoadUserProfile  = $true
        WorkingDirectory = $folder
        PassThru         = $true
    }
    $process = Start-Process @start
    $null = $process.Handle
    if (-not $process.WaitForExit(120000)) {
        $process.Kill($true)
        throw 'the second user''s program did not end'
    }
    # Another sign-in begins with no key in memory once this one's profile is unloaded.
    Start-Sleep -Seconds 3
    if (-not (Test-Path $out)) { throw "the second user's program wrote nothing (exit $($process.ExitCode))" }
    Get-Answers $out "$folder\$id.notes"
}

# One question: what was answered, each line behind the question's name. With -Wanted the text has to
# be in it, with -Unwanted it must not.
function Ask([string] $what, [string[]] $answers, [string] $Wanted, [string] $Unwanted) {
    foreach ($line in $answers) {
        # As written: 'failed' is in the line of a test that passed, '0 failed'.
        if ($line -cmatch '^step (open|read|store|clear)|panicked|FAILED') { Note "${what}: $line" }
    }
    $all = $answers -join "`n"
    $isBad = $all -cmatch 'panicked|FAILED' -or
        ($Wanted -and -not $all.Contains($Wanted)) -or ($Unwanted -and $all.Contains($Unwanted))
    if ($isBad) {
        Note "${what}: NOT as wanted"
        $script:isBad = $true
    }
}

try {
    Remove-Probe
    $built = cargo test --locked -p framebind-plugin-secure-store-desktop --lib --no-run --message-format=json |
        ForEach-Object { $_ | ConvertFrom-Json } |
        Where-Object { $_.executable -and $_.target.name -eq 'framebind_plugin_secure_store_desktop' }
    if (@($built).Count -ne 1) { throw 'the test program was not found' }
    New-Item -ItemType Directory $folder | Out-Null
    # S-1-5-32-545 is the group of the users, whatever its name is in this Windows' language.
    icacls $folder /grant '*S-1-5-32-545:(OI)(CI)M' | Out-Null
    Copy-Item $built.executable $exe

    $first, $second, $third, $fourth = 1..4 | ForEach-Object { New-Password }
    # Made as the password is changed below: the cmdlets for users can refuse to load in this shell.
    $machine = [System.DirectoryServices.DirectoryEntry]::new("WinNT://$env:COMPUTERNAME,computer")
    $account = $machine.Children.Add($user, 'user')
    $null = $account.Invoke('SetPassword', [object[]] @($first))
    $account.CommitChanges()
    $users = [System.Security.Principal.SecurityIdentifier]::new('S-1-5-32-545')
    $users = $users.Translate([System.Security.Principal.NTAccount]).Value.Split('\')[-1]
    $group = [System.DirectoryServices.DirectoryEntry]::new("WinNT://$env:COMPUTERNAME/$users,group")
    $null = $group.Invoke('Add', [object[]] @("WinNT://$env:COMPUTERNAME/$user,user"))
    Set-Service seclogon -StartupType Manual
    Start-Service seclogon
    # A password may be changed on the day it was set.
    net accounts /minpwage:0 | Out-Null

    Ask 'the user stores' (Invoke-AsUser $first "store $folder\of-user.blob;read;open $folder\of-user.blob") -Wanted 'step read: the secret'
    Ask 'the runner opens the user''s file' (Invoke-Here "open $folder\of-user.blob") -Wanted 'step open' -Unwanted 'the secret'
    Ask 'the runner stores' (Invoke-Here "store $folder\of-runner.blob;read") -Wanted 'step read: the secret'
    Ask 'the user opens the runner''s file' (Invoke-AsUser $first "open $folder\of-runner.blob") -Wanted 'step open' -Unwanted 'the secret'

    # The access list of the runner's own folder, as it is inherited.
    $store = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'org.example.securestoreprobe\secure-store'
    foreach ($place in $store, "$store\s-token.blob") {
        $list = Get-Acl $place
        $who = $list.Access | ForEach-Object {
            $sid = $_.IdentityReference.Translate([System.Security.Principal.SecurityIdentifier]).Value
            if ($sid -like 'S-1-5-21-*') { $sid = "a user, ...-$($sid.Split('-')[-1])" }
            "$sid $($_.AccessControlType) $($_.FileSystemRights) inherited=$($_.IsInherited)"
        }
        Note "access of $(Split-Path $place -Leaf): $($who -join '; ')"
    }
    Ask 'the runner clears' (Invoke-Here 'clear;read') -Wanted 'step read: None'

    # The change that needs the old password, as a user makes it.
    $null = $account.Invoke('ChangePassword', [object[]] @($first, $second))
    Ask 'after the user changed the password' (Invoke-AsUser $second "read;open $folder\of-user.blob") -Wanted 'step read: the secret'

    $keys = "C:\Users\$user\AppData\Roaming\Microsoft\Protect"
    Rename-Item $keys 'Protect.away' -Force
    Ask 'with the master keys away' (Invoke-AsUser $second "read;open $folder\of-user.blob") -Wanted 'step open' -Unwanted 'the secret'
    if (Test-Path $keys) { Remove-Item $keys -Recurse -Force }
    Rename-Item "$keys.away" 'Protect' -Force
    Ask 'with the master keys back' (Invoke-AsUser $second 'read') -Wanted 'step read: the secret'

    # The reset, which asks for no old password.
    $null = $account.Invoke('SetPassword', [object[]] @($third))
    $reset = Invoke-AsUser $third "read;open $folder\of-user.blob"
    Ask 'after an administrator reset it' $reset -Wanted 'step open' -Unwanted 'the secret'
    if (($reset -join "`n").Contains('Windows 0x8009000b')) {
        Note 'the reset: 0x8009000B, as the design expects'
    } else {
        Note 'the reset: ANOTHER CODE than the design expects (blob/codes.rs, the design''s sections 3.3 and 5.6)'
    }
    $null = $account.Invoke('SetPassword', [object[]] @($second))
    Ask 'with the old password set again' (Invoke-AsUser $second 'read') -Wanted 'step read'
    $null = $account.Invoke('SetPassword', [object[]] @($fourth))
    Ask 'a new secret after another reset' (Invoke-AsUser $fourth "store $folder\later.blob;read") -Wanted 'step read: the secret'
} catch {
    Note "STOPPED: $($_.Exception.Message) (line $($_.InvocationInfo.ScriptLineNumber))"
    $script:isBad = $true
} finally {
    try {
        Remove-Probe
        Note 'the second user, its profile and the folder are gone'
    } catch {
        Note "LEFT BEHIND: $($_.Exception.Message)"
        $script:isBad = $true
    }
}
$level = if ($script:isBad) { 'error' } else { 'notice' }
Write-Output "::$level title=Users and passwords::$(($lines -join "`n").Replace('%', '%25').Replace("`n", '%0A'))"
if ($script:isBad) { exit 1 }
exit 0
