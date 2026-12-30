import test from 'node:test';
import assert from 'node:assert/strict';
import { loadConfig, RedactedValue } from '../src/config/index.js';
import {
  constantTimeEq,
  generatePkcePair,
  isDisallowedIp,
  JwtManager,
  validateExternalUrlSsrf,
  validatePrefix,
} from '../src/security/index.js';
import { redactSensitiveText } from '../src/utils/format.js';

function baseEnv(extra = {}) {
  return {
    DISCORD_TOKEN: 'test-token-value',
    DISCORD_CLIENT_ID: '123456789012345678',
    DATABASE_URL: 'postgres://ripple:p%40ss@localhost:5432/ripple',
    LAVALINK_NODE_1_HOST: '::1',
    LAVALINK_NODE_1_PASSWORD: 'super-secret-password',
    LAVALINK_NODE_1_PORT: '2333',
    ENVIRONMENT: 'development',
    ...extra,
  };
}

test('config loads IPv6 Lavalink node, URL-encoded DB creds, optional Spotify disabled, redacts secrets', () => {
  const cfg = loadConfig(baseEnv(), 'all');
  assert.equal(cfg.lavalinkNodes.length, 1);
  assert.equal(cfg.lavalinkNodes[0].restBaseUrl, 'http://[::1]:2333');
  assert.equal(cfg.spotify, null);
  assert.equal(String(cfg.discord.token), '[REDACTED]');
  assert.equal(JSON.stringify(cfg.lavalinkNodes[0].password), '"[REDACTED]"');
  assert.equal(String(new RedactedValue('abc')), '[REDACTED]');
});

test('config fails clearly when mandatory DATABASE_URL is missing', () => {
  const env = baseEnv();
  delete env.DATABASE_URL;
  assert.throws(() => loadConfig(env, 'all'), /DATABASE_URL/);
});

test('JWT HS256 issue, verify, and tamper rejection', () => {
  const jwt = new JwtManager('x'.repeat(40), 60);
  const tok = jwt.issueAccessToken({ userId: '999', username: 'alice', isDev: false, sessionId: 's1' });
  const claims = jwt.verifyAccessToken(tok);
  assert.equal(claims.sub, '999');
  assert.equal(claims.is_dev, false);
  assert.throws(() => jwt.verifyAccessToken(`${tok}tamper`));
  assert.throws(() => new JwtManager('short'));
});

test('PKCE, constantTimeEq, and secret text redaction', () => {
  const { verifier, challenge } = generatePkcePair();
  assert.ok(verifier.length >= 32);
  assert.ok(challenge.length >= 32);
  assert.equal(constantTimeEq('abc', 'abc'), true);
  assert.equal(constantTimeEq('abc', 'abd'), false);
  assert.equal(constantTimeEq('abc', 'abcd'), false);
  const redacted = redactSensitiveText('Authorization: Bearer supersecret123 next');
  assert.ok(!redacted.includes('supersecret123'));
});

test('SSRF policy blocks private, loopback, link-local, metadata, and IPv6 local addresses', async () => {
  for (const ip of ['127.0.0.1', '10.0.0.1', '172.16.5.4', '192.168.1.1', '169.254.169.254', '100.64.0.1', '::1', 'fc00::1', 'fe80::1', '::ffff:127.0.0.1']) {
    assert.equal(isDisallowedIp(ip), true, `Expected ${ip} to be blocked`);
  }
  assert.equal(isDisallowedIp('93.184.216.34'), false);
  await assert.rejects(() => validateExternalUrlSsrf('http://127.0.0.1:2333/test'));
  await assert.rejects(() => validateExternalUrlSsrf('http://169.254.169.254/latest/meta-data/'));
  await assert.rejects(() => validateExternalUrlSsrf('file:///etc/passwd'));
  await assert.rejects(() => validateExternalUrlSsrf('https://user:pass@example.com'));
  const okUrl = await validateExternalUrlSsrf('https://93.184.216.34/audio');
  assert.equal(okUrl.hostname, '93.184.216.34');
});

test('prefix validation handles trimming, empty/none, internal whitespace, max length, and mentions', () => {
  assert.equal(validatePrefix('  r!  '), 'r!');
  assert.equal(validatePrefix('none'), '');
  assert.equal(validatePrefix('   '), '');
  assert.throws(() => validatePrefix('a b'));
  assert.throws(() => validatePrefix('123456'));
  assert.throws(() => validatePrefix('<@1>'));
  assert.throws(() => validatePrefix('@everyone'));
});
