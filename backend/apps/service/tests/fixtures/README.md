# TLS fixtures for the JWKS tests

Test-only material, no production trust and no secret: the CA keys were made for
these tests and are not kept in the repository.

`backend/apps/service/src/jwks.rs` includes these four files with `include_str!`.
The tests serve `server.pem` from a local HTTPS server, trust `ca.pem`, and must
reject `other-ca.pem`.

| File | Purpose |
| --- | --- |
| `ca.pem` | root that signed `server.pem` |
| `other-ca.pem` | unrelated root, for the untrusted-certificate test |
| `server.pem`, `server.key` | server certificate for `localhost` and `127.0.0.1` |

Valid until 2036-12-10. Regenerate with the same names and subject alternative
names:

```sh
openssl req -x509 -newkey rsa:2048 -nodes -keyout ca.key -out ca.pem -days 3650 \
  -subj "/CN=Tracersaurus test CA" \
  -addext "basicConstraints=critical,CA:TRUE" \
  -addext "keyUsage=critical,keyCertSign,cRLSign"

openssl req -x509 -newkey rsa:2048 -nodes -keyout other-ca.key -out other-ca.pem -days 3650 \
  -subj "/CN=Tracersaurus other test CA" \
  -addext "basicConstraints=critical,CA:TRUE" \
  -addext "keyUsage=critical,keyCertSign,cRLSign"

openssl req -newkey rsa:2048 -nodes -keyout server.key -out server.csr -subj "/CN=localhost"
printf 'subjectAltName=DNS:localhost,IP:127.0.0.1\nbasicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\n' > ext.cnf
openssl x509 -req -in server.csr -CA ca.pem -CAkey ca.key -CAcreateserial \
  -out server.pem -days 3650 -extfile ext.cnf
```

Commit `ca.pem`, `other-ca.pem`, `server.pem` and `server.key` only. The root
`.gitignore` ignores `*.pem` and `*.key` and re-includes exactly these four.
