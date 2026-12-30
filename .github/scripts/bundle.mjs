import {createCipheriv, createDecipheriv, randomBytes} from 'node:crypto';
import {readFileSync, writeFileSync} from 'node:fs';

const [mode, date] = process.argv.slice(2);
if (!/^\d{4}-\d\d-\d\d$/.test(date)) throw Error('Invalid report date');
const key = Buffer.from(process.env.BUNDLE_KEY ?? '', 'hex');
if (key.length !== 32) throw Error('Missing bundle key');
const context = Buffer.from('daily-v2-' + (process.env.BRIEFING_EDITION ?? 'general') + '-' + date);
if (mode === 'seal') {
  const iv = randomBytes(12);
  const cipher = createCipheriv('aes-256-gcm', key, iv);
  cipher.setAAD(context);
  const data = cipher.update(readFileSync('ready.tar'));
  writeFileSync('ready.enc', Buffer.concat([iv, data, cipher.final(), cipher.getAuthTag()]));
} else if (mode === 'open') {
  const data = readFileSync('ready.enc');
  const cipher = createDecipheriv('aes-256-gcm', key, data.subarray(0, 12));
  cipher.setAAD(context);
  cipher.setAuthTag(data.subarray(-16));
  writeFileSync('ready.tar', Buffer.concat([cipher.update(data.subarray(12, -16)), cipher.final()]));
} else throw Error('Invalid mode');
