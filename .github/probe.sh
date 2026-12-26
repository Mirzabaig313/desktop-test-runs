#!/usr/bin/env bash
# Trial only: each question with a time limit, its answer as a note of the run.
export MSYS2_ARG_CONV_EXCL='*'
say() { # title, text
  local text=${2//'%'/%25}; text=${text//$'\r'/}; text=${text//$'\n'/%0A}
  echo "::notice title=$1::$text"
}
ask() { # title, program, words...
  local title=$1 begin=$SECONDS out code; shift
  timeout -k 5 60 "$@" </dev/null >"$RUNNER_TEMP/out.txt" 2>&1; code=$?
  out="$(tail -c 6000 "$RUNNER_TEMP/out.txt")"
  all+="== $title: exit $code after $((SECONDS - begin)) s"$'\n'"$out"$'\n'
}
reg="$(cygpath -u "$SYSTEMROOT")/System32/reg.exe"
tool=target/debug/framebind.exe
v='HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
all=""
ask build "$reg" query "$v" /v CurrentBuildNumber
ask sdk "$reg" query 'HKLM\SOFTWARE\Microsoft\Microsoft SDKs\Windows\v10.0' /v InstallationFolder /reg:32
ask kits "$reg" query 'HKLM\SOFTWARE\Microsoft\Windows Kits\Installed Roots' /v KitsRoot10 /reg:32
ask long-paths "$reg" query 'HKLM\SYSTEM\CurrentControlSet\Control\FileSystem' /v LongPathsEnabled
ask missing-value "$reg" query "$v" /v NoSuchValueOfFramebind
ask vulkan "$reg" query 'HKLM\SOFTWARE\Khronos\Vulkan\Drivers'
for class in '{4d36e968-e325-11ce-bfc1-08002be10318}' '{5c4c3332-344d-483c-8739-259e934c9cc8}'; do
  ask "class $class" "$reg" query "HKLM\\SYSTEM\\CurrentControlSet\\Control\\Class\\$class" /s /v VulkanDriverName
done
say "registry" "$all"; all=""
vswhere="$(cygpath -u 'C:\Program Files (x86)')/Microsoft Visual Studio/Installer/vswhere.exe"
x64=Microsoft.VisualStudio.Component.VC.Tools.x86.x64
ask vs-x64 "$vswhere" -latest -requires $x64 -products '*' -property installationPath -utf8
ask vs-arm "$vswhere" -latest -requires Microsoft.VisualStudio.Component.VC.Tools.ARM64 -products '*' -property installationPath -utf8
ask vs-none "$vswhere" -latest -requires No.Such.Component -products '*' -property installationPath -utf8
ask vs-all "$vswhere" -prerelease -all -products '*' -property installationPath -utf8
say "vswhere" "$all"; all=""
ask doctor-offline "$tool" doctor --offline
ask doctor-verbose "$tool" -v doctor --offline
ask doctor-windows "$tool" doctor --offline --platforms windows
say "doctor" "$all"; all=""
printf '@chcp 850 >nul\r\n@target\\debug\\framebind.exe doctor --offline\r\n' >"$RUNNER_TEMP/p850.cmd"
printf '@chcp 932 >nul\r\n@target\\debug\\framebind.exe doctor --offline\r\n' >"$RUNNER_TEMP/p932.cmd"
ask page-850 cmd.exe /d /c "$(cygpath -w "$RUNNER_TEMP/p850.cmd")"
ask page-932 cmd.exe /d /c "$(cygpath -w "$RUNNER_TEMP/p932.cmd")"
say "code pages" "$all"; all=""
key='HKCU\Software\Microsoft\Windows\CurrentVersion\Policies\System'
ask policy-on "$reg" add "$key" /v DisableRegistryTools /t REG_DWORD /d 2 /f
ask policy-reg "$reg" query "$v" /v CurrentBuildNumber
ask policy-doctor "$tool" doctor --offline
ask tar "$(cygpath -u "$SYSTEMROOT")/System32/tar.exe" --version
say "policy" "$all"
say "processes" "$(ps -W | grep -iE 'framebind|reg\.exe|vswhere|cmd\.exe|rustup|java|adb' | cut -c1-160)"
exit 0
