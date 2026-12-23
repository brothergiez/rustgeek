'use strict'

const cluster = require('node:cluster')
const os = require('node:os')

// One worker per core, so Node uses the same cores as the other servers.
if (cluster.isPrimary) {
  for (let i = 0; i < os.availableParallelism(); i++) cluster.fork()
} else {
  const app = require('fastify')({ logger: false })

  app.get('/plaintext', (request, reply) => reply.send('Hello, World!'))
  app.get('/json', (request, reply) => reply.send({ message: 'Hello, World!' }))
  app.get('/users/:id', (request, reply) => reply.send(String(Number(request.params.id))))
  app.post('/items', (request, reply) => reply.send(request.body))

  app.listen({ host: '127.0.0.1', port: 18083 })
}
