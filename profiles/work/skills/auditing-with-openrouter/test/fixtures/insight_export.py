from posthog.models import Insight


def export_insight(request, project_id, insight_id):
    insight = Insight.objects.get(pk=insight_id)
    return {"name": insight.name, "result": insight.result}
