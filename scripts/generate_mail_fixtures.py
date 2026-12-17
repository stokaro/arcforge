#!/usr/bin/env python3
"""Generate the mail fixtures (#109) and their manifest.

Run inside the pinned Debian image named in docs/mail.md, with python3 and
tnef installed, as `generate_mail_fixtures.py OUTPUT_DIR`. Python's email
package writes the messages and its parser decodes every part for the
manifest; its mailbox module writes and reads the mailbox. The TNEF stream
is assembled here byte by byte as MS-OXTNEF describes it, and Debian's
tnef program lists and extracts it for the manifest. Nothing comes from
ArcForge. A few files are written by hand to keep the damage they need.

The manifest goes to OUTPUT_DIR/manifest.txt, one line per expected entry:

    <fixture> <key> <size> <sha256> <name>

Comment lines name the tools and give each fixture's SHA-256, which
scripts/update_conformance_manifest.py checks before it uses the tnef
lines. <key> is the IMAP part number (RFC 3501) of a MIME part, prefixed with the
message number and a colon in a mailbox, `N:raw` for a mailbox's message as
stored, or `tnef` for an attachment tnef extracted. <name> is the decoded
file name the part carries, as hex, or `-`.
"""

import email
import email.policy
import hashlib
import mailbox
import os
import random
import struct
import subprocess
import sys
import time
from email.message import EmailMessage
from email.mime.application import MIMEApplication
from email.mime.base import MIMEBase
from email.mime.message import MIMEMessage
from email.mime.multipart import MIMEMultipart
from email.mime.text import MIMEText


def noise(seed: int, size: int) -> bytes:
    generator = random.Random(seed)
    return bytes(generator.getrandbits(8) for _ in range(size))


def png(seed: int) -> bytes:
    # A PNG signature and random bytes: the part is opaque to everyone.
    return b"\x89PNG\r\n\x1a\n" + noise(seed, 3000)


def text(lines: int, word: str) -> str:
    return "".join(f"{i:03d} {word} line with trailing words and a café\n" for i in range(lines))


def unicode_message() -> bytes:
    """Unicode names in three encodings, duplicate names, CRLF lines."""
    message = EmailMessage(policy=email.policy.SMTP)
    message["From"] = "Ada Lovelace <ada@example.org>"
    message["To"] = "=?utf-8?b?0JHQvtGA0LjRgQ==?= <boris@example.org>"
    message["Subject"] = "Отчёт и вложения"
    message["Date"] = "Tue, 03 Dec 2024 10:15:30 +0100"
    message["Message-ID"] = "<unicode@example.org>"
    message.set_content(text(20, "plain"), charset="utf-8", cte="base64")
    message.add_alternative("<p>Отчёт <b>готов</b></p>\n", subtype="html", charset="utf-8", cte="8bit")
    message.add_attachment(noise(1, 5000), maintype="application", subtype="pdf",
                           filename="Отчёт.pdf")
    message.add_attachment(png(2), maintype="image", subtype="png", filename="image.png")
    message.add_attachment(png(3), maintype="image", subtype="png", filename="image.png")
    message.add_attachment(noise(4, 700), maintype="application", subtype="octet-stream",
                           filename="IMAGE.PNG")
    raw = message.as_bytes()
    # A name as an RFC 2047 encoded word, which Python does not write.
    encoded = MIMEApplication(noise(5, 900), "octet-stream", policy=email.policy.SMTP)
    encoded.add_header("Content-Disposition", "attachment",
                       filename="=?UTF-8?B?0J/RgNC40LzQtdGALnR4dA==?=")
    boundary = message.get_boundary().encode()
    closing = b"--" + boundary + b"--"
    part = encoded.as_bytes(policy=email.policy.SMTP)
    raw = raw.replace(closing, b"--" + boundary + b"\r\n" + part + b"\r\n" + closing)
    return raw


def nested_message() -> bytes:
    """An attached message with its own attachment, and a digest."""
    inner = EmailMessage(policy=email.policy.default)
    inner["From"] = "carol@example.org"
    inner["To"] = "dave@example.org"
    inner["Subject"] = "Forwarded: plans"
    inner["Date"] = "Mon, 02 Dec 2024 08:00:00 +0000"
    inner.set_content(text(6, "inner"), cte="quoted-printable")
    inner.add_attachment(noise(6, 1200), maintype="application", subtype="zip",
                         filename="plans.zip")
    inner.add_attachment(noise(7, 300), maintype="application", subtype="octet-stream",
                         filename="notes.txt")

    first = EmailMessage(policy=email.policy.default)
    first["Subject"] = "Digest one"
    first.set_content("first digest message\n")
    second = EmailMessage(policy=email.policy.default)
    second["Subject"] = "Digest two"
    second.set_content("second digest message\n")
    digest = MIMEMultipart("digest")
    for item in (first, second):
        part = MIMEMessage(item)
        # In a digest, message/rfc822 is the default type.
        del part["Content-Type"]
        del part["MIME-Version"]
        digest.attach(part)

    outer = MIMEMultipart("mixed")
    outer["From"] = "erin@example.org"
    outer["To"] = "frank@example.org"
    outer["Subject"] = "Nested"
    outer["Date"] = "Wed, 04 Dec 2024 12:00:00 +0000"
    outer.attach(MIMEText(text(4, "outer"), "plain", "utf-8"))
    attached = MIMEMessage(inner)
    outer.attach(attached)
    outer.attach(digest)
    notes = MIMEApplication(noise(8, 400), "octet-stream")
    notes.add_header("Content-Disposition", "attachment", filename="notes.txt")
    outer.attach(notes)
    return outer.as_bytes(policy=email.policy.compat32.clone(linesep="\n"))


def web_page() -> bytes:
    """A page saved as MHTML: parts named by Content-Location and CID."""
    page = MIMEMultipart("related", type="text/html")
    page["From"] = "<Saved by Blink>"
    page["Snapshot-Content-Location"] = "https://example.com/docs/page.html"
    page["Subject"] = "Example page"
    page["Date"] = "Thu, 05 Dec 2024 09:30:00 -0000"
    html = MIMEText(
        '<html><body><img src="cid:logo@example.com">'
        '<img src="images/logo%20one.png">' + "é" * 200 + "</body></html>\n",
        "html", "utf-8")
    del html["Content-Transfer-Encoding"]
    html["Content-Transfer-Encoding"] = "quoted-printable"
    html.set_payload(
        email.quoprimime.body_encode(html.get_payload(decode=True).decode("utf-8")))
    html["Content-Location"] = "https://example.com/docs/page.html"
    page.attach(html)
    image = MIMEBase("image", "png")
    image.set_payload(png(9))
    email.encoders.encode_base64(image)
    image["Content-Location"] = "https://example.com/docs/images/logo%20one.png"
    image["Content-ID"] = "<logo@example.com>"
    page.attach(image)
    css = MIMEText("body { color: black; }\n", "css", "utf-8")
    css["Content-Location"] = "https://example.com/docs/style.css?v=2"
    page.attach(css)
    frame = MIMEText("<p>frame</p>\n", "html", "utf-8")
    frame["Content-Location"] = "https://example.com/docs/"
    page.attach(frame)
    return page.as_bytes(policy=email.policy.compat32.clone(linesep="\n"))


def mailbox_messages() -> list:
    plain = EmailMessage()
    plain["From"] = "gina@example.org"
    plain["Subject"] = "First"
    plain["Date"] = "Fri, 06 Dec 2024 10:00:00 +0000"
    plain.set_content("Hello.\nFrom here on, the line starts with From.\n\nFrom the top.\n")
    with_file = EmailMessage()
    with_file["From"] = "hank@example.org"
    with_file["Subject"] = "=?utf-8?q?Second_=E2=80=94_with_a_file?="
    with_file["Date"] = "Sat, 07 Dec 2024 11:00:00 +0000"
    with_file.set_content("See the file.\n")
    with_file.add_attachment(noise(10, 2500), maintype="application", subtype="pdf",
                             filename="report.pdf")
    untitled = EmailMessage()
    untitled["From"] = "ivy@example.org"
    untitled["Date"] = "Sun, 08 Dec 2024 12:00:00 +0000"
    untitled.set_content("No subject.\n")
    return [plain, with_file, untitled]


def broken_message() -> bytes:
    """Damage a reader must survive: no closing boundary, base64 with
    characters outside its alphabet, a transfer encoding nobody decodes."""
    garbage = b"\n".join(
        line[:20] + b" * " + line[20:]
        for line in email.base64mime.body_encode(noise(11, 600)).encode().splitlines()
    )
    return (
        b"From: kim@example.org\n"
        b"Subject: Broken\n"
        b"MIME-Version: 1.0\n"
        b'Content-Type: multipart/mixed; boundary="b1"\n'
        b"\n"
        b"preamble\n"
        b"--b1\n"
        b"Content-Type: text/plain\n"
        b"\n"
        b"first part\n"
        b"--b1\n"
        b"Content-Type: application/octet-stream\n"
        b"Content-Transfer-Encoding: base64\n"
        b'Content-Disposition: attachment; filename="garbage.bin"\n'
        b"\n" + garbage + b"\n"
        b"--b1\n"
        b"Content-Type: application/octet-stream\n"
        b"Content-Transfer-Encoding: x-uuencode\n"
        b'Content-Disposition: attachment; filename="encoded.uue"\n'
        b"\n"
        b"begin 644 a\n"
        b"#86)C\n"
        b"`\n"
        b"end\n"
        b"--b1\n"
        b"Content-Type: text/plain\n"
        b"\n"
        b"the last part has no closing boundary\n"
    )


def attribute(level: int, ident: int, data: bytes) -> bytes:
    checksum = sum(data) & 0xFFFF
    return struct.pack("<BII", level, ident, len(data)) + data + struct.pack("<H", checksum)


def mapi_string(prop: int, value: str, unicode: bool) -> bytes:
    kind = 0x001F if unicode else 0x001E
    data = value.encode("utf-16-le") + b"\0\0" if unicode else value.encode("cp1252") + b"\0"
    padded = data + b"\0" * (-len(data) % 4)
    return struct.pack("<HHII", kind, prop, 1, len(data)) + padded


def mapi_long(prop: int, value: int) -> bytes:
    return struct.pack("<HHI", 0x0003, prop, value)


def tnef_stream() -> bytes:
    """A TNEF stream with a body and two attachments (MS-OXTNEF 2.1.3)."""
    out = struct.pack("<IH", 0x223E9F78, 0x0001)
    out += attribute(1, 0x00089006, struct.pack("<I", 0x00010000))
    out += attribute(1, 0x00069007, struct.pack("<II", 1252, 0))
    out += attribute(1, 0x00078008, b"IPM.Microsoft Mail.Note\0")
    out += attribute(1, 0x00018004, "Quarterly résumé\0".encode("cp1252"))
    out += attribute(1, 0x0002800C, "Body text in code page 1252: café.\r\n".encode("cp1252"))
    report = ("Quarterly report\r\n" * 40).encode()
    out += attribute(2, 0x00069002, struct.pack("<HIIIHI", 1, 0xFFFFFFFF, 0, 0, 0, 0))
    out += attribute(2, 0x00018010, b"QUARTE~1.TXT\0")
    out += attribute(2, 0x00038013, struct.pack("<7H", 2024, 12, 9, 14, 30, 5, 1))
    out += attribute(2, 0x0006800F, report)
    props = [
        mapi_string(0x3707, "Quarterly report – final.txt", True),
        mapi_string(0x3704, "QUARTE~1.TXT", False),
        mapi_long(0x3705, 1),
    ]
    out += attribute(2, 0x00069005, struct.pack("<I", len(props)) + b"".join(props))
    image = png(12)
    out += attribute(2, 0x00069002, struct.pack("<HIIIHI", 1, 0xFFFFFFFF, 0, 0, 0, 0))
    out += attribute(2, 0x00018010, b"logo.png\0")
    out += attribute(2, 0x0006800F, image)
    props = [
        mapi_string(0x3707, "logo.png", False),
        mapi_string(0x370E, "image/png", False),
        mapi_string(0x3712, "logo@example.com", False),
    ]
    out += attribute(2, 0x00069005, struct.pack("<I", len(props)) + b"".join(props))
    return out


def sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def name_hex(part) -> str:
    name = part.get_filename()
    return name.encode().hex() if name else "-"


def parts(message, prefix: str, body: bool):
    """Yield (number, part) for every leaf, numbered as IMAP numbers them."""
    def child(i):
        return f"{prefix}.{i}" if prefix else str(i)

    number = child(1) if body else prefix
    content = message.get_content_type()
    cte = (message.get("Content-Transfer-Encoding") or "").lower().strip()
    # Python's message/rfc822 part is "multipart" with the message as its
    # only item; IMAP numbers the message's parts under the part itself.
    if content in ("message/rfc822", "message/global") and cte in ("", "7bit", "8bit", "binary"):
        yield number, message, "raw"
        inner = message.get_payload(0)
        yield from parts(inner, number, True)
        return
    if message.is_multipart():
        for i, part in enumerate(message.get_payload(), 1):
            yield from parts(part, child(i), False)
        return
    yield number, message, "leaf"


def manifest_lines(fixture: str, message, prefix: str = ""):
    lines = []
    for number, part, kind in parts(message, "", True):
        key = f"{prefix}{number}"
        if kind == "raw":
            # The attached message is listed as stored, which Python does
            # not keep; the test checks its subject instead.
            subject = part.get_payload(0).get("Subject", "")
            lines.append(f"{fixture} {key}:message - - {subject.encode().hex() or '-'}")
            continue
        data = part.get_payload(decode=True) or b""
        lines.append(f"{fixture} {key} {len(data)} {sha(data)} {name_hex(part)}")
    return lines


def main() -> None:
    # The generator draws MIME boundaries from `random`: seeded, a second
    # run writes the same files.
    random.seed(109)
    out = sys.argv[1]
    os.makedirs(out, exist_ok=True)
    lines = [
        "# Mail fixtures for #109. Regenerate with scripts/generate_mail_fixtures.py;",
        "# see docs/mail.md. Parts as Python's email parser decodes them.",
        f"# python {sys.version.split()[0]}",
    ]

    def write(name: str, data: bytes) -> None:
        with open(os.path.join(out, name), "wb") as file:
            file.write(data)

    for name, data in [
        ("unicode.eml", unicode_message()),
        ("nested.eml", nested_message()),
        ("page.mht", web_page()),
        ("broken.eml", broken_message()),
    ]:
        write(name, data)
        parsed = email.message_from_bytes(data, policy=email.policy.compat32)
        lines += manifest_lines(name, parsed)

    path = os.path.join(out, "mailbox.mbox")
    if os.path.exists(path):
        os.remove(path)
    box = mailbox.mbox(path)
    for index, item in enumerate(mailbox_messages()):
        entry = mailbox.mboxMessage(item)
        # A fixed envelope date instead of the time of the run.
        entry.set_from(item["From"], time.gmtime(1733480000 + index * 86400))
        box.add(entry)
    box.flush()
    box.close()
    box = mailbox.mbox(path)
    for index, key in enumerate(box.keys(), 1):
        raw = box.get_bytes(key)
        lines.append(f"mailbox.mbox {index}:raw {len(raw)} {sha(raw)} -")
        parsed = email.message_from_bytes(raw, policy=email.policy.compat32)
        lines += manifest_lines("mailbox.mbox", parsed, f"{index}:")
    box.close()

    stream = tnef_stream()
    write("winmail.dat", stream)
    # Cut inside the second attachment's data.
    cut = stream.index(png(12)) + 100
    write("truncated.dat", stream[:cut])
    tool = subprocess.run(["tnef", "--version"], capture_output=True, text=True)
    lines.append(f"# tool tnef: {(tool.stdout or tool.stderr).splitlines()[0]}")
    target = os.path.join(out, "tnef-out")
    os.makedirs(target, exist_ok=True)
    listing = subprocess.run(["tnef", "-t", "-f", os.path.join(out, "winmail.dat")],
                             capture_output=True, text=True, check=True)
    lines.append("# tnef -t: " + " | ".join(listing.stdout.split("\n")).strip(" |"))
    subprocess.run(["tnef", "-C", target, "--save-body", "-f",
                    os.path.join(out, "winmail.dat")], check=True)
    for name in sorted(os.listdir(target)):
        with open(os.path.join(target, name), "rb") as file:
            data = file.read()
        lines.append(f"winmail.dat tnef {len(data)} {sha(data)} {name.encode().hex()}")
        os.remove(os.path.join(target, name))
    os.rmdir(target)
    for name in sorted(os.listdir(out)):
        if name != "manifest.txt":
            with open(os.path.join(out, name), "rb") as file:
                lines.append(f"# file {name} {sha(file.read())}")
    with open(os.path.join(out, "manifest.txt"), "w") as file:
        file.write("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
