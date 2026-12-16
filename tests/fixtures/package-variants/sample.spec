Name: archive-checks
Version: 1
Release: 1
Summary: Text for the package reader
License: MIT
BuildArch: noarch
%description
Two data files for ArcForge's tests. This package has no installation scripts.
%install
install -d "%{buildroot}/usr/share/archive-checks"
printf 'Morning\n' > "%{buildroot}/usr/share/archive-checks/one"
printf 'Evening\n' > "%{buildroot}/usr/share/archive-checks/two"
touch -d @1782907200 "%{buildroot}/usr/share/archive-checks/"*
%files
/usr/share/archive-checks/*
