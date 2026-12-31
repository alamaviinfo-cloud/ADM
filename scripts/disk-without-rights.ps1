# For a computer that is thrown away afterwards (GitHub's): a small FAT disk, V:. Like a memory stick
# it knows no owners and no rights, and an add-on's box must not reach it all the same: the tests of
# prism-addon-box look there when ADDON_BOX_FOLDER names it.
$ErrorActionPreference = 'Stop'
$steps = New-TemporaryFile
@(
  "create vdisk file=`"$env:SystemDrive\adm-fat.vhd`" maximum=128 type=expandable"
  'attach vdisk'
  'create partition primary'
  'format fs=fat32 quick'
  'assign letter=V'
) | Set-Content $steps
diskpart /s $steps
if (-not (Test-Path V:\)) { throw 'there is no disk V:' }
'ADDON_BOX_FOLDER=V:\' >> $env:GITHUB_ENV
