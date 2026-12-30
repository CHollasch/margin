// The only place that talks to the app. Message shapes are defined in messages.rs.

const handlers = {};

/** Registers what to do when the app sends an event of this type. */
export const on = (type, handler) => { handlers[type] = handler; };

export const send = (type, fields = {}) => window.ipc.postMessage(JSON.stringify({ type, ...fields }));

window.margin = { receive: (event) => handlers[event.type]?.(event) };
