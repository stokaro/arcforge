#!/usr/bin/env python3
"""List the headers and parts of a rebuilt EML file with Python's parser.

    python3 -I parse_eml.py FILE
"""

import email
import email.policy
import hashlib
import sys

with open(sys.argv[1], "rb") as file:
    message = email.message_from_binary_file(file, policy=email.policy.default)
for name in ("From", "To", "Subject", "Date", "Message-ID", "Received"):
    if message[name]:
        print(f"{name}: {message[name]}")
for part in message.walk():
    if part.is_multipart():
        if part.get_content_type() == "message/rfc822":
            print("message/rfc822", part.get_content()["Subject"])
        continue
    data = part.get_payload(decode=True)
    digest = hashlib.sha256(data).hexdigest()
    print(part.get_content_type(), part.get_filename(), len(data), digest)
