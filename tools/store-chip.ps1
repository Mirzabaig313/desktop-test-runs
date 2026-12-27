# Whether this machine has a security chip (TPM), and what Windows says where there is none: its
# service, and the provider of keys in the chip. It makes no key and changes nothing.
$ErrorActionPreference = 'Continue'
$lines = [System.Collections.Generic.List[string]]::new()
$lines.Add("build $([Environment]::OSVersion.Version)")

try {
    $chip = Get-Tpm -ErrorAction Stop | Select-Object TpmPresent, TpmReady, LockoutCount
    $lines.Add("Get-Tpm: present=$($chip.TpmPresent) ready=$($chip.TpmReady) lockout=$($chip.LockoutCount)")
} catch {
    $lines.Add(('Get-Tpm: refused, 0x{0:X8}' -f $_.Exception.HResult))
}
$tool = tpmtool getdeviceinformation 2>&1 | ForEach-Object { "$_".Trim() } | Where-Object { $_ }
$lines.Add("tpmtool, exit ${LASTEXITCODE}: $($tool -join ' | ')")

Add-Type -Namespace Probe -Name Chip -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)]
public struct DeviceInfo { public uint StructVersion, TpmVersion, InterfaceType, ImpRevision; }

[DllImport("tbs.dll", ExactSpelling = true)]
public static extern uint Tbsi_GetDeviceInfo(uint size, ref DeviceInfo info);

[DllImport("ncrypt.dll", ExactSpelling = true, CharSet = CharSet.Unicode)]
public static extern uint NCryptOpenStorageProvider(out IntPtr provider, string name, uint flags);

[DllImport("ncrypt.dll", ExactSpelling = true, CharSet = CharSet.Unicode)]
public static extern uint NCryptOpenKey(IntPtr provider, out IntPtr key, string name, uint legacySpec, uint flags);

[DllImport("ncrypt.dll", ExactSpelling = true)]
public static extern uint NCryptFreeObject(IntPtr item);
'@
$info = New-Object Probe.Chip+DeviceInfo
$info.StructVersion = 1
$code = [Probe.Chip]::Tbsi_GetDeviceInfo(16, [ref] $info)
$lines.Add(('Tbsi_GetDeviceInfo: 0x{0:X8}, version {1}' -f $code, $info.TpmVersion))
foreach ($name in 'Microsoft Platform Crypto Provider', 'Microsoft Software Key Storage Provider') {
    $provider = [IntPtr]::Zero
    $code = [Probe.Chip]::NCryptOpenStorageProvider([ref] $provider, $name, 0)
    $lines.Add(('open "{0}": 0x{1:X8}' -f $name, $code))
    if ($code -eq 0) {
        $key = [IntPtr]::Zero
        # A key that nobody made. 0x40 is NCRYPT_SILENT_FLAG.
        $code = [Probe.Chip]::NCryptOpenKey($provider, [ref] $key, 'framebind-probe-no-such-key', 0, 0x40)
        $lines.Add(('  open a key that is not there: 0x{0:X8}' -f $code))
        if ($key -ne [IntPtr]::Zero) { $null = [Probe.Chip]::NCryptFreeObject($key) }
        $null = [Probe.Chip]::NCryptFreeObject($provider)
    }
}
Write-Output $lines
Write-Output "::notice title=The security chip::$(($lines -join "`n").Replace('%', '%25').Replace("`n", '%0A'))"
exit 0
