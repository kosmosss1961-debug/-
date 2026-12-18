import test from 'node:test';
import assert from 'node:assert/strict';
import {
  isBlockedIpAddress,
  validatePeerId,
  validatePhoneNumber,
  validatePublicProxyTarget,
} from './proxyGuard';

test('isBlockedIpAddress blocks loopback, RFC1918 private, and link-local metadata IPs', () => {
  assert.equal(isBlockedIpAddress('127.0.0.1'), true);
  assert.equal(isBlockedIpAddress('10.0.0.5'), true);
  assert.equal(isBlockedIpAddress('172.16.10.2'), true);
  assert.equal(isBlockedIpAddress('192.168.1.1'), true);
  assert.equal(isBlockedIpAddress('169.254.169.254'), true);
  assert.equal(isBlockedIpAddress('::1'), true);
  assert.equal(isBlockedIpAddress('::ffff:127.0.0.1'), true);

  assert.equal(isBlockedIpAddress('94.130.18.42'), false);
  assert.equal(isBlockedIpAddress('149.154.167.50'), false);
});

test('validatePublicProxyTarget blocks localhost and private IPv4 targets', async () => {
  const localRes = await validatePublicProxyTarget('localhost', 1080);
  assert.equal(localRes.ok, false);

  const loopbackRes = await validatePublicProxyTarget('127.0.0.1', 10808);
  assert.equal(loopbackRes.ok, false);

  const publicRes = await validatePublicProxyTarget('94.130.18.42', 1080);
  assert.equal(publicRes.ok, true);
});

test('validatePhoneNumber and validatePeerId sanitize and reject invalid input', () => {
  assert.equal(validatePhoneNumber('+7 (999) 123-45-67'), '+79991234567');
  assert.equal(validatePhoneNumber('abc123'), null);

  assert.equal(validatePeerId('-1001234567890'), '-1001234567890');
  assert.equal(validatePeerId('../etc/passwd'), null);
});
