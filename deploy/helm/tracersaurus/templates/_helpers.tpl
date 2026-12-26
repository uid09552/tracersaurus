{{- define "tracersaurus.fullname" -}}
{{- printf "%s" .Release.Name | trunc 40 | trimSuffix "-" -}}
{{- end -}}

{{- define "tracersaurus.labels" -}}
app.kubernetes.io/name: tracersaurus
app.kubernetes.io/instance: {{ .Release.Name }}
app.kubernetes.io/version: {{ .Chart.AppVersion | quote }}
app.kubernetes.io/managed-by: {{ .Release.Service }}
helm.sh/chart: {{ printf "%s-%s" .Chart.Name .Chart.Version | quote }}
{{- end -}}

{{- define "tracersaurus.selector" -}}
app.kubernetes.io/name: tracersaurus
app.kubernetes.io/instance: {{ .root.Release.Name }}
app.kubernetes.io/component: {{ .component }}
{{- end -}}

{{/* image reference: repository:tag@digest */}}
{{- define "tracersaurus.image" -}}
{{- $tag := .image.tag | default .root.Chart.AppVersion -}}
{{- if .image.digest -}}
{{- printf "%s:%s@%s" .image.repository $tag .image.digest -}}
{{- else -}}
{{- printf "%s:%s" .image.repository $tag -}}
{{- end -}}
{{- end -}}

{{/* pod and container security: non-root, read-only root, no capabilities */}}
{{- define "tracersaurus.podSecurity" -}}
securityContext:
  runAsNonRoot: true
  runAsUser: {{ .user }}
  runAsGroup: {{ .user }}
  fsGroup: {{ .user }}
  seccompProfile:
    type: RuntimeDefault
{{- end -}}

{{- define "tracersaurus.containerSecurity" -}}
securityContext:
  allowPrivilegeEscalation: false
  readOnlyRootFilesystem: true
  capabilities:
    drop: ["ALL"]
{{- end -}}

{{- define "tracersaurus.pullSecrets" -}}
{{- with .Values.images.pullSecrets }}
imagePullSecrets:
{{- toYaml . | nindent 2 }}
{{- end }}
{{- end -}}

{{/* Webhooks (ADR 0028). Service, worker and migration validate the same configuration,
     so each gets all of it; nothing while no host is allowed. */}}
{{- define "tracersaurus.webhookEnv" -}}
{{- if .Values.webhooks.allowedHosts }}
- name: TRACERSAURUS_WEBHOOK_ALLOWED_HOSTS
  value: {{ join "," .Values.webhooks.allowedHosts | quote }}
{{- with .Values.webhooks.privateHosts }}
- name: TRACERSAURUS_WEBHOOK_PRIVATE_HOSTS
  value: {{ join "," . | quote }}
{{- end }}
- name: TRACERSAURUS_WEBHOOK_SIGNING_KEY
  valueFrom:
    secretKeyRef:
      name: {{ required "webhooks.signingKey.existingSecret is required when webhooks.allowedHosts is set" .Values.webhooks.signingKey.existingSecret }}
      key: {{ .Values.webhooks.signingKey.key }}
{{- end }}
{{- end -}}
