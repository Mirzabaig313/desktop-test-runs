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
$script:isAnswered = $false
$script:sid = ''
$script:now = ''
$script:before = ''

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

# The same as the second user, with the profile loaded, as a sign-in does. A program that is started
# as another user keeps the variables of the one that starts it, and Windows can look for the user's
# folders through them, so the ones that name a user are set to the second user's.
function Invoke-AsUser([string] $password, [string] $steps) {
    $id = [guid]::NewGuid().ToString('N')
    $script = "$folder\$id.cmd"
    $out = "$folder\$id.txt"
    Set-Content -Path $script -Encoding ascii -Value @(
        '@echo off'
        "set `"USERNAME=$user`""
        "set `"USERPROFILE=$home2`""
        "set `"HOMEPATH=$($home2.Substring(2))`""
        "set `"APPDATA=$home2\AppData\Roaming`""
        "set `"LOCALAPPDATA=$home2\AppData\Local`""
        "set `"TEMP=$folder`""
        "set `"TMP=$folder`""
        "set FRAMEBIND_STORE_STEPS=folder;$steps"
        "set FRAMEBIND_STORE_NOTES=$folder\$id.notes"
        "`"$exe`" --ignored --exact --nocapture $test > `"$out`" 2>&1"
    )
    Start-AsUser $password $script
    if (-not (Test-Path $out)) { throw 'the second user''s program wrote nothing' }
    Get-Answers $out "$folder\$id.notes"
}

# Runs a command file as the second user and waits for its end.
function Start-AsUser([string] $password, [string] $script) {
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
    # 101 is a test that failed: its notes and its panic are read behind this.
    if ($process.ExitCode -notin 0, 101) {
        throw "the second user's program ended with $($process.ExitCode)"
    }
}

# One question: what was answered, each line behind the question's name. With -Wanted the text has to
# be in it, with -Unwanted it must not. An answer counts only when each step could be made: `COULD
# NOT`, a panic, a missing step or no answer is "NOT ANSWERED" and a failure. It leaves in
# $script:isAnswered whether it was one.
function Ask([string] $what, [string[]] $answers, [int] $Steps, [string] $Wanted, [string] $Unwanted) {
    $said = @($answers | Where-Object { $_ -cmatch '^step (open|read|store|clear|folder)' })
    foreach ($line in $answers) {
        if ($line -cmatch '^step (open|read|store|clear|folder)|panicked|FAILED') { Note "${what}: $line" }
    }
    $all = $answers -join "`n"
    $script:isAnswered = $said.Count -eq $Steps -and $all -cnotmatch 'COULD NOT|panicked|FAILED'
    if (-not $script:isAnswered) {
        Note "${what}: NOT ANSWERED ($($said.Count) of $Steps steps)"
        $script:isBad = $true
        return
    }
    if (($Wanted -and -not $all.Contains($Wanted)) -or ($Unwanted -and $all.Contains($Unwanted))) {
        Note "${what}: NOT as wanted"
        $script:isBad = $true
    }
}

# One part of the questions. What stops it is said, and the parts behind it are asked all the same.
$unanswered = [System.Collections.Generic.List[string]]::new()
function Part([string] $name, [scriptblock] $body) {
    $script:isAnswered = $false
    try {
        & $body
    } catch {
        Note "${name}: STOPPED, $(Hide $_.Exception.Message) (line $($_.InvocationInfo.ScriptLineNumber))"
        $script:isAnswered = $false
        $script:isBad = $true
    }
    if (-not $script:isAnswered) { $unanswered.Add($name) }
}

# A text without the user's number and name.
function Hide([string] $text) {
    $number = if ($script:sid) { $script:sid } else { 'S-1-0-0' }
    $text.Replace($number, '<number>').Replace($user, '<user>')
}

# Windows' code and the store's answer, in one line.
function Say-Code([string] $what, [string[]] $answers) {
    if (-not $script:isAnswered) { return }
    $line = $answers | Where-Object { $_ -cmatch '^step open: ' } | Select-Object -First 1
    Note "ANSWER, ${what}: $($line -replace '^step open: ')"
}

# The file of the master key that a file of ours was encrypted under has the key's id for its name.
# The id stands in Windows' block behind the version, the provider and the key's own version, so at
# byte 30 of our file: with a bit of it changed Windows says that it has no such key.
function Get-KeyName([string] $copy) {
    $bytes = [System.IO.File]::ReadAllBytes($copy)
    [guid]::new([byte[]] $bytes[30..45]).ToString()
}

# Where files of this name are, hidden ones and system files too.
function Find-File([string] $name) {
    $places = "$env:SystemDrive\Users", "$env:SystemRoot\System32\Microsoft\Protect", "$env:SystemRoot\ServiceProfiles"
    foreach ($place in $places) {
        Get-ChildItem -LiteralPath $place -Recurse -Force -File -Filter $name -ErrorAction SilentlyContinue |
            ForEach-Object FullName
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

    # The first sign-in makes the profile. Only then does Windows say where it is.
    Set-Content -Path "$folder\first.cmd" -Encoding ascii -Value '@exit /b 0'
    Start-AsUser $first "$folder\first.cmd"
    $script:sid = Find-User
    $home2 = (Get-CimInstance Win32_UserProfile -Filter "SID='$($script:sid)'").LocalPath
    if (-not $home2 -or -not (Test-Path "$home2\AppData\Local")) { throw 'the second user has no profile' }
    Note 'the second user has a profile with its folder of local app data'

    Ask 'the user stores' (Invoke-AsUser $first "store $folder\of-user.blob;read;open $folder\of-user.blob") -Steps 4 -Wanted 'step read: the secret'
    if (-not $script:isAnswered) { throw 'the second user could not store, and every other question needs that file' }
    $script:now = $first
    Ask 'the runner opens the user''s file' (Invoke-Here "open $folder\of-user.blob") -Steps 1 -Unwanted 'the secret'
    Ask 'the runner stores' (Invoke-Here "store $folder\of-runner.blob;read") -Steps 2 -Wanted 'step read: the secret'
    Ask 'the user opens the runner''s file' (Invoke-AsUser $first "open $folder\of-runner.blob") -Steps 2 -Unwanted 'the secret'

    # The access list of the runner's own folder, as it is inherited.
    $store = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'org.example.securestoreprobe\secure-store'
    foreach ($place in $store, "$store\s-token.blob") {
        $list = Get-Acl $place
        $who = $list.Access | ForEach-Object {
            # Not `$sid`: this block runs in the script's own scope, and the second run lost the user's
            # number here, so it looked for the keys in a folder of another name.
            $entry = $_.IdentityReference.Translate([System.Security.Principal.SecurityIdentifier]).Value
            if ($entry -like 'S-1-5-21-*') { $entry = "a user, ...-$($entry.Split('-')[-1])" }
            "$entry $($_.AccessControlType) $($_.FileSystemRights) inherited=$($_.IsInherited)"
        }
        Note "access of $(Split-Path $place -Leaf): $($who -join '; ')"
    }
    Ask 'the runner clears' (Invoke-Here 'clear;read') -Steps 2 -Wanted 'step read: None'

    Part 'the password changed by the user' {
        # The change that needs the old password, as a user makes it.
        $null = $account.Invoke('ChangePassword', [object[]] @($script:now, $second))
        $script:now = $second
        $answers = Invoke-AsUser $script:now "read;open $folder\of-user.blob"
        Ask 'after the user changed the password' $answers -Steps 3 -Wanted 'step read: the secret'
        Say-Code 'after the user changed the password' $answers
    }

    Part 'the master key away and back' {
        $key = Get-KeyName "$folder\of-user.blob"
        $usual = "$home2\AppData\Roaming\Microsoft\Protect\$($script:sid)"
        Note "the usual folder of the keys is there: $(Test-Path -LiteralPath $usual), and has the key's file: $(Test-Path -LiteralPath "$usual\$key")"
        # What the user sees of it, and what the runner does.
        Set-Content -Path "$folder\look.cmd" -Encoding ascii -Value @(
            '@echo off'
            "dir /a /s /b `"$home2\$key*`" > `"$folder\look.txt`" 2>&1"
            'exit /b 0'
        )
        Start-AsUser $script:now "$folder\look.cmd"
        foreach ($line in Get-Content "$folder\look.txt") { Note "the user sees: $((Hide $line).Replace($key, '<key>'))" }
        $found = @(Find-File $key)
        Note "the runner finds the key's file in $($found.Count) places"
        foreach ($file in $found) {
            $item = Get-Item -LiteralPath $file -Force
            Note "the key's file: $((Hide $file).Replace($key, '<key>')), $($item.Attributes)"
        }
        if ($found.Count -eq 0) {
            $around = "$home2\AppData\Roaming\Microsoft"
            foreach ($item in Get-ChildItem -LiteralPath $around -Force) {
                Note "beside it, in the user's Roaming\Microsoft: $(Hide $item.Name), $($item.Attributes)"
            }
            throw 'the file of the master key is in none of the places that were searched'
        }
        New-Item -ItemType Directory "$folder\away" | Out-Null
        $moved = @{}
        try {
            foreach ($file in $found) {
                $place = "$folder\away\$($moved.Count)"
                Move-Item -LiteralPath $file -Destination $place -Force
                $moved[$place] = $file
            }
            $answers = Invoke-AsUser $script:now "read;open $folder\of-user.blob"
            Ask 'with the master key away' $answers -Steps 3
            Say-Code 'with the master key away' $answers
        } finally {
            foreach ($place in $moved.Keys) { Move-Item -LiteralPath $place -Destination $moved[$place] -Force }
        }
        $isAwayAnswered = $script:isAnswered
        $answers = Invoke-AsUser $script:now "read;open $folder\of-user.blob"
        Ask 'with the master key back' $answers -Steps 3 -Wanted 'step read: the secret'
        Say-Code 'with the master key back' $answers
        $script:isAnswered = $script:isAnswered -and $isAwayAnswered
    }

    Part 'the reset by an administrator' {
        # It asks for no old password.
        $before = $script:now
        $null = $account.Invoke('SetPassword', [object[]] @($third))
        $script:before = $before
        $script:now = $third
        $answers = Invoke-AsUser $script:now "read;open $folder\of-user.blob"
        Ask 'after an administrator reset it' $answers -Steps 3
        Say-Code 'after an administrator reset it (the design expects 0x8009000b, KeyLost)' $answers
    }

    Part 'the old password set again' {
        if (-not $script:before) { throw 'there was no reset before it' }
        $null = $account.Invoke('SetPassword', [object[]] @($script:before))
        $script:now = $script:before
        $answers = Invoke-AsUser $script:now "read;open $folder\of-user.blob"
        Ask 'with the old password set again' $answers -Steps 3
        Say-Code 'with the old password set again' $answers
    }

    Part 'a new secret after a reset' {
        $null = $account.Invoke('SetPassword', [object[]] @($fourth))
        $script:now = $fourth
        $answers = Invoke-AsUser $script:now "store $folder\later.blob;read;open $folder\later.blob"
        Ask 'a new secret after a reset' $answers -Steps 4 -Wanted 'step read: the secret'
        Say-Code 'a new secret after a reset' $answers
    }
    if ($unanswered.Count) { Note "NOT ANSWERED: $($unanswered -join '; ')" } else { Note 'every part was answered' }
} catch {
    Note "STOPPED: $(Hide $_.Exception.Message) (line $($_.InvocationInfo.ScriptLineNumber))"
    $script:isBad = $true
} finally {
    try {
        Remove-Probe
        Note 'the second user, its profile and the folder are gone'
    } catch {
        Note "LEFT BEHIND: $(Hide $_.Exception.Message)"
        $script:isBad = $true
    }
}
$level = if ($script:isBad) { 'error' } else { 'notice' }
Write-Output "::$level title=Users and passwords::$(($lines -join "`n").Replace('%', '%25').Replace("`n", '%0A'))"
if ($script:isBad) { exit 1 }
exit 0
