# Makes "GlideLight": a copy of a Linux that runs without a virtual machine (WSL 1), for the terminal.
# The Linux it is copied from is only read. Not copied: Docker, keys, passwords, histories, caches.
#   .\light.ps1 [-From Ubuntu]        to take it away again: wsl --unregister GlideLight
param([string]$From = 'Ubuntu')
$env:WSL_UTF8 = 1
if ((wsl.exe -l -q) -contains 'GlideLight') { Write-Host 'There is one already.'; exit 1 }
$user = (wsl.exe -d $From --exec id -un).Trim()
$tar = Join-Path $env:TEMP 'glide-light.tar'
function Linux($distro, $who, $script, $arg) {
    ($script -replace "`r", '') | wsl.exe -d $distro -u $who --exec bash -s -- $arg
    if ($LASTEXITCODE -ne 0) { throw "Linux says $LASTEXITCODE" }
}
try {
    Write-Host 'Copying, this takes some minutes...'
    Linux $From root @'
cd / && tar --one-file-system --numeric-owner --xattrs -cf "$(wslpath -u "$1")" \
 --exclude=./var/lib/docker --exclude=./var/lib/containerd --exclude=./var/cache/apt/archives --exclude='./var/lib/apt/lists/*' \
 --exclude='./var/log/*' --exclude='./tmp/*' --exclude='./var/tmp/*' --exclude=./snap --exclude=./var/lib/snapd --exclude=./swapfile \
 --exclude='./home/*/.cache' --exclude='./home/*/.ssh' --exclude='./home/*/.gnupg' --exclude='./home/*/.kube' --exclude='./home/*/.docker' \
 --exclude='./home/*/.terraform.d' --exclude='./home/*/.aws' --exclude='./home/*/.config/gh' --exclude='./home/*/.git-credentials' \
 --exclude='./home/*/.*_history' --exclude=./root/.ssh --exclude='./root/.*_history' --exclude='./usr/bin/docker*' \
 --exclude='./usr/bin/containerd*' --exclude=./usr/lib/modules --exclude=./usr/lib/firmware . 2>/dev/null
[ $? -le 1 ]
'@ $tar
    wsl.exe --import GlideLight (Join-Path $env:LOCALAPPDATA 'GlideLight') $tar --version 1
    if ($LASTEXITCODE -ne 0) { throw 'Windows could not import it.' }
    # Glide writes down which name servers the network has; the list of WSL 1 itself is not always right.
    Linux GlideLight root @'
printf '[boot]\nsystemd=false\n\n[network]\ngenerateResolvConf=false\n\n[user]\ndefault=%s\n' "$2" > /etc/wsl.conf
ln -sfn "$(wslpath -u "$1")/Glide/resolv.conf" /etc/resolv.conf
'@ @($env:LOCALAPPDATA, $user)
    # What WSL 1 cannot do itself: unpack with the tar of Ubuntu, and start node and php. Docker is
    # asked of the Linux with a virtual machine.
    Linux GlideLight root @'
export DEBIAN_FRONTEND=noninteractive
d=$(wslpath -u "$1")
command -v bsdtar > /dev/null || { apt-get update -q; apt-get install -yq --no-install-recommends libarchive-tools; } > /dev/null 2>&1
command -v bsdtar > /dev/null && install -m 755 "$d/tar" /usr/local/bin/tar
install -m 755 "$d/glide-fit" /usr/local/sbin/glide-fit
install -m 755 "$d/docker" /usr/local/bin/docker && ln -sfn docker /usr/local/bin/gdocker
echo 'DPkg::Post-Invoke { "/usr/local/sbin/glide-fit || true"; };' > /etc/apt/apt.conf.d/99glide-fit
glide-fit
'@ $PSScriptRoot
    wsl.exe --terminate GlideLight | Out-Null
    Write-Host 'Done. The switch is in the settings of Glide, under Terminal.'
} finally {
    Remove-Item $tar -ErrorAction SilentlyContinue
}
