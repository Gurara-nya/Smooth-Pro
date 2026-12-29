"""Package an explicit set of offline Windows app distributions. No network access."""
import argparse
import hashlib
import json
import os
from pathlib import Path, PureWindowsPath
import re
import shutil
import struct
import subprocess
import zipfile
from io import BytesIO

BASE = Path(__file__).resolve().parent
OUT = BASE / 'out'
WORK = BASE / 'build'
LOCK = BASE / 'components.lock.json'
MAGIC = b'\x00SmoothPro.Package.v1\x00'


def digest(data):
    return hashlib.sha256(data).hexdigest()


def check_path(s):
    if not s or re.search(r'[\\:*?"<>|\x00-\x1f]', s) or any(
        not part or part in ('.', '..') or part.endswith((' ', '.')) or
        PureWindowsPath(part).is_reserved() for part in s.split('/')
    ):
        raise ValueError('Invalid package path ' + s)
    return s


def package(catalog, source, reuse, pin):
    ids = set()
    folders = []
    locked = {}
    resources = []
    if pin and reuse:
        raise ValueError('Pin only local, reviewed inputs')
    for a in catalog['Apps']:
        key = a['Id']
        if not re.fullmatch('[a-z][a-z0-9-]*', key) or key in ids:
            raise ValueError('Duplicate or invalid component ' + key)
        ids.add(key)
        folder = check_path(a['Folder']).lower() + '/'
        if any(folder.startswith(f) or f.startswith(folder) for f in folders):
            raise ValueError('Overlapping package directories')
        folders.append(folder)
        check_path(a['Name'])
        if '/' in a['Name'] or a['Exe'] not in a['Files'] or not a['Exe'].endswith('.exe'):
            raise ValueError('Invalid name or executable')
        tag = MAGIC + key.encode('ascii') + b'\x00'
        if reuse:
            i = reuse.index(tag) + len(tag)
            size, = struct.unpack_from('<I', reuse, i)
            z = zipfile.ZipFile(BytesIO(reuse[i+4:i+4+size]))
        files = {}
        for name in a['Files']:
            check_path(name)
            if name.lower() in (n.lower() for n in files):
                raise ValueError('Duplicate file ' + name)
            data = z.read(name) if reuse else (source / key / name).read_bytes()
            if name.lower().endswith(('.dll', '.exe')):
                if data[:2] != b'MZ' or re.search(rb'(?i)[a-z]:\\Users\\', data.replace(b'\0', b'')):
                    raise ValueError('Inspect this binary before distribution: ' + name)
            files[name] = data
        if reuse:
            z.close()
        hashes = {n: digest(d) for n, d in files.items()}
        if 'SHA256SUMS.txt' in files:
            for line in files['SHA256SUMS.txt'].decode('utf-8-sig').splitlines():
                h, n = line.split('  ', 1)
                if hashes.get(n) != h.lower():
                    raise ValueError(f'{key}/{n} differs from its distribution checksum')
        locked[key] = hashes
        raw = BytesIO()
        with zipfile.ZipFile(raw, 'w') as archive:
            for n, d in files.items():
                archive.writestr(zipfile.ZipInfo(n), d, compress_type=zipfile.ZIP_DEFLATED, compresslevel=6)
        blob = raw.getvalue()
        resource = WORK / (key + '.bin')
        resource.write_bytes(tag + struct.pack('<I',len(blob)) + blob)
        resources.append((resource, key))
        a['Bytes'] = sum(map(len, files.values()))
        a['Offset'] = len(tag) + 4
        a['Hashes'] = hashes
    if len(ids) == 0 or len(ids) != len({a['Name'].lower() for a in catalog['Apps']}):
        raise ValueError('Missing apps or duplicate shortcut names')
    for link in catalog['Links']:
        if not link['Needs'] or not set(link['Needs']) <= ids or link.get('Unless') not in ids | {None}:
            raise ValueError('Unknown app in link')
    if pin:
        LOCK.write_text(json.dumps(locked, indent=2, ensure_ascii=False)+'\n',encoding='utf8')
    if json.loads(LOCK.read_text(encoding='utf8')) != locked:
        raise ValueError('Package digests changed. Review inputs before pinning.')
    config = WORK / 'catalog.json'
    config.write_text(json.dumps(catalog, ensure_ascii=False), encoding='utf8')
    resources.append((config,'catalog'))
    return resources


def compile_center(version, resources, tests):
    sdk = Path(os.environ['ProgramFiles']) / 'dotnet/sdk'
    csc = max((d for d in sdk.iterdir() if re.fullmatch(r'\d+\.\d+\.\d+', d.name)),
              key=lambda d: tuple(map(int,d.name.split('.')))) / 'Roslyn/bincore/csc.dll'
    refs = Path(os.environ['ProgramFiles(x86)']) / 'Reference Assemblies/Microsoft/Framework/.NETFramework/v4.7.2'
    libs = ['mscorlib','System','System.Core','System.Xml','System.IO.Compression','System.Web.Extensions',
            'System.Xaml','Microsoft.CSharp','WindowsBase','PresentationCore','PresentationFramework']
    target = WORK / 'Checks.exe' if tests else OUT / f'Smooth-Pro-{version}-Setup-x64.exe'
    info = WORK / 'Version.cs'
    info.write_text(f'[assembly: System.Reflection.AssemblyVersion("{version}.0")]\n', encoding='utf8')
    args = ['dotnet',csc,'/nologo','/noconfig','/nostdlib+','/deterministic+','/optimize+','/warnaserror+',
            '/platform:x64','/langversion:10','/utf8output','/codepage:65001','/win32manifest:src/app.manifest',
            '/win32icon:src/smooth.ico','/out:'+str(target),'/pathmap:'+str(BASE)+'=/src']
    args += ['/r:'+str(refs / (name+'.dll')) for name in libs]
    args += ['/resource:'+str(p)+','+k for p,k in resources]
    args += sorted((BASE/'src').glob('*.cs'))+[info]
    if tests:
        args += ['/target:exe','/define:CHECKS','/main:Smooth.Checks', *sorted((BASE/'tests').glob('*.cs'))]
    else:
        args += ['/target:winexe']
    subprocess.run(args,cwd=BASE,check=True)
    return target


def main():
    cli = argparse.ArgumentParser()
    cli.add_argument('--input',type=Path,default=WORK/'input')
    cli.add_argument('--reuse',type=Path,help='Read pinned component files from an existing installer without executing it')
    cli.add_argument('--pin',action='store_true',help='Refresh checksums from reviewed inputs')
    cli.add_argument('--test',action='store_true')
    opt = cli.parse_args()
    WORK.mkdir(exist_ok=True)
    OUT.mkdir(exist_ok=True)
    catalog = json.loads((BASE/'components.json').read_text(encoding='utf8'))
    version = catalog['Version']
    if not re.fullmatch(r'\d+\.\d+\.\d+',version):
        raise ValueError('Use a three-part version')
    resources = package(catalog,opt.input,opt.reuse.read_bytes() if opt.reuse else None,opt.pin)
    target = compile_center(version,resources,False)
    if opt.test:
        checks = compile_center(version,resources,True)
        subprocess.run([checks, target, WORK],cwd=BASE,check=True)
    pro = next((a for a in catalog['Apps'] if a['Id']=='pro'),None)
    assets = [target]
    if pro:
        archive = OUT / f'Smooth-Pro-{version}-Desktop-Source.zip'
        with zipfile.ZipFile(BytesIO((WORK/'pro.bin').read_bytes()[pro['Offset']:])) as z:
            archive.write_bytes(z.read('source.zip'))
        assets.append(archive)
    (OUT/'SHA256SUMS.txt').write_text(''.join(f'{digest(f.read_bytes())}  {f.name}\n' for f in assets),encoding='ascii')
    print(target, target.stat().st_size, 'bytes')


if __name__=='__main__':
    main()
