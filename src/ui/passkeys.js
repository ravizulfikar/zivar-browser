// Hands requests for passkeys to Zivar when the person keeps them there. The private keys never
// come here: Zivar signs, and only for the site that the page really belongs to.
(function () {
  if (window.__zvPasskeyBridge) return;
  window.__zvPasskeyBridge = true;
  window.__zvVirtualPasskey = false;

  if (!navigator.credentials) return;
  const origCreate = navigator.credentials.create ? navigator.credentials.create.bind(navigator.credentials) : null;
  const origGet = navigator.credentials.get ? navigator.credentials.get.bind(navigator.credentials) : null;

  const toB64Url = (source) => {
    const bytes = ArrayBuffer.isView(source)
      ? new Uint8Array(source.buffer, source.byteOffset, source.byteLength)
      : new Uint8Array(source);
    let bin = "";
    for (const byte of bytes) bin += String.fromCharCode(byte);
    return btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  };
  const fromB64Url = (text) => {
    const bin = atob(text.replace(/-/g, "+").replace(/_/g, "/"));
    return Uint8Array.from(bin, (c) => c.charCodeAt(0)).buffer;
  };

  const waiting = new Map();
  let last = 0;
  const ask = (op, details) => new Promise((resolve) => {
    waiting.set(++last, resolve);
    window.ipc.postMessage(JSON.stringify({ type: "passkey", op, request: last, ...details }));
  });
  window.__zvPasskeyAnswer = (request, answer) => {
    const resolve = waiting.get(request);
    waiting.delete(request);
    if (resolve) resolve(answer);
  };

  const credential = (answer, response) => ({
    id: answer.id,
    rawId: fromB64Url(answer.id),
    type: "public-key",
    authenticatorAttachment: "platform",
    getClientExtensionResults: () => ({}),
    response: { clientDataJSON: fromB64Url(answer.clientData), ...response },
  });

  if (origCreate) {
    navigator.credentials.create = async function (options) {
      const pk = window.__zvVirtualPasskey && options && options.publicKey;
      if (!pk) return origCreate(options);
      const rpId = (pk.rp && pk.rp.id) || location.hostname;
      const answer = await ask("create", {
        rp_id: rpId,
        rp_name: (pk.rp && pk.rp.name) || rpId,
        user_name: (pk.user && (pk.user.name || pk.user.displayName)) || "user",
        challenge: toB64Url(pk.challenge),
      });
      if (!answer) return origCreate(options);
      return credential(answer, {
        attestationObject: fromB64Url(answer.attestation),
        getTransports: () => ["internal"],
        getAuthenticatorData: () => fromB64Url(answer.authData),
        getPublicKeyAlgorithm: () => -7,
      });
    };
  }

  if (origGet) {
    navigator.credentials.get = async function (options) {
      const pk = window.__zvVirtualPasskey && options && options.publicKey;
      if (!pk) return origGet(options);
      const answer = await ask("get", {
        rp_id: pk.rpId || location.hostname,
        allowed: (pk.allowCredentials || []).map((one) => toB64Url(one.id)),
        challenge: toB64Url(pk.challenge),
      });
      // Zivar has none for this site, so another authenticator may.
      if (!answer) return origGet(options);
      return credential(answer, {
        authenticatorData: fromB64Url(answer.authData),
        signature: fromB64Url(answer.signature),
        userHandle: new TextEncoder().encode(answer.userName).buffer,
      });
    };
  }
})();
