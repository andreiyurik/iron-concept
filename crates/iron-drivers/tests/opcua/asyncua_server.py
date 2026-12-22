import asyncio
import hashlib
import socket
import sys
from datetime import datetime, timezone
from pathlib import Path

from asyncua import Server, ua
from asyncua.crypto.cert_gen import setup_self_signed_certificate
from asyncua.crypto.permission_rules import User, UserRole
from cryptography.x509.oid import ExtendedKeyUsageOID

URI = "urn:iron:test-server"


class Users:
    def get_user(self, iserver, username=None, password=None, certificate=None):
        if username is None or (username, password) == ("operator", "correct horse"):
            return User(role=UserRole.User, name=username)
        return None


def data(value, kind, status=ua.StatusCodes.Good):
    return ua.DataValue(ua.Variant(value, kind), StatusCode=ua.StatusCode(status), SourceTimestamp=datetime.now(timezone.utc))


async def main(port, directory):
    key, certificate = directory / "server.pem", directory / "server.der"
    await setup_self_signed_certificate(key, certificate, URI, socket.gethostname(), [ExtendedKeyUsageOID.SERVER_AUTH], {})
    server = Server(user_manager=Users())
    await server.init()
    await server.set_application_uri(URI)
    server.set_endpoint(f"opc.tcp://127.0.0.1:{port}/iron/test")
    server.set_security_policy(
        [
            ua.SecurityPolicyType.NoSecurity,
            ua.SecurityPolicyType.Basic256Sha256_SignAndEncrypt,
            ua.SecurityPolicyType.Aes128Sha256RsaOaep_SignAndEncrypt,
            ua.SecurityPolicyType.Aes256Sha256RsaPss_SignAndEncrypt,
        ]
    )
    await server.load_certificate(str(certificate))
    await server.load_private_key(str(key))
    space = await server.register_namespace("urn:iron:plant")
    nodes = {}
    for name, value, kind in [
        ("Level", 0.0, ua.VariantType.Double),
        ("Steady", 42, ua.VariantType.Int16),
        ("Setpoint", 1, ua.VariantType.Int16),
        ("ReadOnly", 1, ua.VariantType.Int16),
        ("Faulty", 1, ua.VariantType.Int16),
        ("Doubtful", 5, ua.VariantType.Int16),
        ("Name", "pump", ua.VariantType.String),
    ]:
        nodes[name] = await server.nodes.objects.add_variable_with_id(
            ua.NodeId(name, space), ua.QualifiedName(name, space), ua.Variant(value, kind)
        )
    await nodes["Setpoint"].set_writable()
    async with server:
        await nodes["Faulty"].write_data_value(data(1, ua.VariantType.Int16, ua.StatusCodes.BadSensorFailure))
        await nodes["Doubtful"].write_data_value(data(5, ua.VariantType.Int16, ua.StatusCodes.UncertainLastUsableValue))
        print(f"ready {space} {hashlib.sha256(certificate.read_bytes()).hexdigest()}", flush=True)
        level = 0.0
        while True:
            await asyncio.sleep(0.1)
            level += 1.0
            await nodes["Level"].write_data_value(data(level, ua.VariantType.Double))


asyncio.run(main(int(sys.argv[1]), Path(sys.argv[2])))
