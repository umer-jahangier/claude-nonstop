'use strict';

// Live events from the gateway and the relay, for the web UI's activity feed and the
// pulses that travel along the rope. Kept in memory only: the last 60 events and
// today's request counts.

const { EventEmitter } = require('events');

const bus = new EventEmitter();
bus.setMaxListeners(100);
const recent = [];
let today = { day: new Date().toDateString(), requests: 0, errors: 0, byKey: {} };

function rollDay() {
  const day = new Date().toDateString();
  if (today.day !== day) today = { day, requests: 0, errors: 0, byKey: {} };
}

function emit(type, data = {}) {
  rollDay();
  if (type === 'request') {
    today.requests += 1;
    if (data.status >= 400) today.errors += 1;
    if (data.keyId) today.byKey[data.keyId] = (today.byKey[data.keyId] || 0) + 1;
  }
  const event = { type, at: Date.now(), ...data };
  recent.push(event);
  if (recent.length > 60) recent.shift();
  bus.emit('event', event);
  return event;
}

// Tells open pages that something changed, without adding it to the activity feed.
function notify(type, data = {}) {
  bus.emit('event', { type, at: Date.now(), ...data });
}

function stats() {
  rollDay();
  return { requestsToday: today.requests, errorsToday: today.errors, byKey: { ...today.byKey } };
}

module.exports = {
  bus,
  emit,
  notify,
  stats,
  recent: () => recent.slice(),
  // For memory.js. A service's own words about a refusal stay in the log only.
  remember: () => ({ recent: recent.map(({ detail, ...e }) => e), today }),
  recall: (m) => {
    if (Array.isArray(m.recent)) recent.unshift(...m.recent.slice(-60));
    if (recent.length > 60) recent.splice(0, recent.length - 60);
    if (m.today && m.today.day === today.day) today = { day: today.day, requests: today.requests + m.today.requests, errors: today.errors + m.today.errors, byKey: { ...m.today.byKey, ...today.byKey } };
  },
};
